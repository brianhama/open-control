// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var Promise = require("bluebird");
var _ = require("lodash");
var router = require("express").Router();
var async = require("async");
var fs = Promise.promisifyAll(require("fs-extra"));
var request = require("request");
var Path = require("path");
var sift = require("sift");
var tls = require("tls");
var child_process = Promise.promisifyAll(require("child_process"));
var net = require("net");
var Joi = require("joi");
const NodeCache = require("node-cache");
var sysmanPortSSL = "5810";
var sysmanIP = "";
var config = require("./config");
var logger = require("./logger");
var rh = require("./routeHelper");
var ev = require("./eventSubscriptions");
const supportScriptsCache = new NodeCache({
  stdTTL: 60,
  checkperiod: 10,
  useClones: true
});
exports.init = function () {
  sysmanIP = config.get("sysmanIP");
  if (!sysmanIP) sysmanIP = config.get("ip");
  return router;
};
var queues = {};
function processOutput(arg1, arg2, arg3) {
  arg2.push(arg1);
  var value = false;
  var value_2 = arg2.join("").split(/(OK|ERROR)\n/g);
  if (value_2.length > 0) {
    arg2.length = 0;
    arg2.push(value_2.pop());
  }
  while (value_2.length) {
    var value_3 = value_2.shift();
    if (value_3 == "OK" || value_3 == "ERROR") return;
    if (value_2[0] == "ERROR" && value_3.indexOf("Authorization required") != -1) {
      arg3("Sysman Error: Must be connected to localhost or have exchanged certificates to access this command.");
      return;
    }
    arg3("", value_3);
  }
}
function queueRequest(arg1_2, callbackArg) {
  if (!arg1_2) arg1_2 = {};
  if (typeof arg1_2 == "string") arg1_2 = {
    command: arg1_2
  };
  if (!arg1_2.ip) arg1_2.ip = sysmanIP;
  if (!arg1_2.command) arg1_2.command = "help";
  if (!arg1_2.closeOnCallback) arg1_2.closeOnCallback = false;
  if (!arg1_2.timeout) arg1_2.timeout = 30000;
  if (!arg1_2.callback) {
    if (callbackArg) {
      arg1_2.callback = callbackArg;
    } else {
      arg1_2.callback = function () {};
    }
  }
  if (!queues[arg1_2.ip]) {
    queues[arg1_2.ip] = initRequestQueue(arg1_2.ip);
  }
  queues[arg1_2.ip].push(arg1_2);
}
function closeClient(arg1_3) {
  if (arg1_3) {
    arg1_3.write("QUIT\n");
    arg1_3.destroy();
  }
  arg1_3 = null;
}
function initRequestQueue(arg1_4) {
  return async.queue((function () {
    var value_4 = null;
    var value_5 = null;
    return function (arg1_5, arg2_2) {
      var callback_2 = function (arg1_6, arg2_3) {
        Promise.try(function () {
          arg1_5.callback(arg1_6, arg2_3);
        }).catch(function (error_2) {
          logger.warn("Exception in sysman calling callback:", error_2.stack);
        });
      };
      connectAsync(value_4, arg1_4, sysmanPortSSL).then(function (value_4Arg) {
        value_4 = value_4Arg;
        var items = [];
        value_4.removeAllListeners("timeout");
        value_4.setTimeout(arg1_5.timeout);
        value_4.on("timeout", function () {
          logger.warn("Unable to contact sysman.  Returning Error.");
          callback_2("ERROR: Sysman Timeout", "");
          if (value_4 && value_4.destroy) value_4.destroy();
          value_4 = null;
        });
        var callback_3 = function (arg1_7, arg2_4) {
          callback_2(arg1_7, arg2_4);
          value_4.removeAllListeners("data");
          value_4.removeAllListeners("error");
          value_4.removeAllListeners("timeout");
          if (arg1_5.closeOnCallback) {
            closeClient(value_4);
            value_4 = null;
          }
          arg2_2();
        };
        value_4.removeAllListeners("data");
        value_4.on("data", function (arg1_8) {
          processOutput(arg1_8, items, callback_3);
        });
        value_4.removeAllListeners("error");
        value_4.on("error", function (arg1_9) {
          callback_2("Sysman ERROR: " + arg1_9.message, "");
          if (value_4 && value_4.destroy) value_4.destroy();
          value_4 = null;
          arg2_2();
        });
        if (value_5 != null) clearTimeout(value_5);
        value_5 = setTimeout(function () {
          logger.verbose("Closing sysman connection to " + arg1_4 + " due to inactivity.");
          closeClient(value_4);
          value_4 = null;
          if (queues[arg1_4]) {
            queues[arg1_4].kill();
            delete queues[arg1_4];
          }
        }, arg1_5.timeout);
        logger.silly("Request:", arg1_5.command);
        value_4.write(arg1_5.command + "\n");
      }).catch(function (error_3) {
        if (value_4 && value_4.destroy) value_4.destroy();
        value_4 = null;
        callback_2("Sysman ERROR: " + error_3.message, null);
        arg2_2();
      });
    };
  })());
}
function connectAsync(arg1_10, arg2_5, arg3_2) {
  return new Promise(function (resolve_2, reject_2) {
    if (arg1_10 && !arg1_10.destroyed) {
      resolve_2(arg1_10);
      return;
    }
    logger.verbose("Connecting sysman client to " + arg2_5 + ":" + arg3_2);
    let value_7 = {
      host: arg2_5,
      port: arg3_2,
      rejectUnauthorized: false,
      handshakeTimeout: 5000
    };
    let callback_4 = function (arg1_11) {
      if (value_6) {
        value_6.end();
        value_6.destroy();
      }
      reject_2(arg1_11);
    };
    let value_8 = setTimeout(function () {
      callback_4(new Error("connect timeout"));
    }, 10000);
    var value_6 = tls.connect(value_7, function () {
      callback_4 = function () {};
      clearTimeout(value_8);
      logger.info("nclient connected");
      resolve_2(value_6);
    });
    value_6.on("data", function (arg1_12) {
      logger.info("nclient data: ", arg1_12);
    });
    value_6.setEncoding("utf8");
    value_6.on("end", function () {
      clearTimeout(value_8);
      logger.info("sysman client end");
      if (value_6 && value_6.destroy) value_6.destroy();
      value_6 = null;
    });
    value_6.on("close", function () {
      clearTimeout(value_8);
      logger.info("sysman client closed");
      if (value_6 && value_6.destroy) value_6.destroy();
      value_6 = null;
    });
    value_6.on("error", function (arg1_13) {
      clearTimeout(value_8);
      callback_4(arg1_13);
    });
  });
}
var asyncRequest = exports.asyncRequest = function (arg1_14) {
  return new Promise(function (resolve_3, reject_3) {
    var callback_5 = function (arg1_15, arg2_6) {
      if (arg1_15) {
        if (!(arg1_15 instanceof Error)) {
          reject_3(new Error(arg1_15));
        } else {
          reject_3(arg1_15);
        }
        return;
      }
      resolve_3(arg2_6);
    };
    queueRequest(arg1_14, callback_5);
  });
};
var Request = exports.Request = queueRequest;
var Versions = exports.Versions = function (arg1_16, arg2_7) {
  if (!arg1_16) arg1_16 = {};
  if (typeof arg1_16 == "function") {
    arg2_7 = arg1_16;
    arg1_16 = {};
  }
  arg1_16.command = "version";
  exports.Request(arg1_16, function (arg1_17, arg2_8) {
    if (arg1_17) {
      arg2_7(arg1_17);
      return;
    }
    var value_9 = {};
    var value_10 = arg2_8.match(/^system-version\s+(\S+)/);
    if (value_10) {
      value_9["system-version"] = value_10[1];
      var value_11 = arg2_8.split("\n").slice(2);
      for (var value_12 = 0; value_12 < value_11.length; value_12++) {
        var value_13 = value_11[value_12].split(/\s\s+/);
        if (value_13.length > 1) {
          value_9[String(value_13[1])] = String(value_13[2]);
        }
      }
    } else {
      var value_11 = arg2_8.substring(arg2_8.indexOf("=====\n") + 6).split("\n");
      for (var value_12 = 0; value_12 < value_11.length; value_12++) {
        var value_13 = value_11[value_12].split(/\s+/);
        if (value_13.length > 1) {
          value_9[String(value_13[1])] = String(value_13[2]);
        }
      }
    }
    arg2_7(null, value_9);
  });
};
var SysInfo = exports.SysInfo = function (arg1_18, arg2_9) {
  if (!arg1_18) arg1_18 = {};
  if (typeof arg1_18 == "function") {
    arg2_9 = arg1_18;
    arg1_18 = {};
  }
  arg1_18.command = "sysinfo";
  exports.Request(arg1_18, function (arg1_19, arg2_10) {
    if (arg1_19) {
      arg2_9(arg1_19);
      return;
    }
    var value_14 = rh.parseXML(arg2_10);
    if (value_14 && value_14.sysinfo) {
      arg2_9(null, value_14.sysinfo);
    } else {
      arg2_9(new Error("sysinfo xml result was not parsable: " + arg2_10));
    }
  });
};
var SysInfoAsync = exports.SysInfoAsync = Promise.promisify(SysInfo);
var ProcPoll = exports.ProcPoll = function (arg1_20, arg2_11) {
  if (!arg1_20) arg1_20 = {};
  if (typeof arg1_20 == "function") {
    arg2_11 = arg1_20;
    arg1_20 = {};
  }
  arg1_20.command = "procpoll";
  exports.Request(arg1_20, function (arg1_21, arg2_12) {
    if (arg1_21) {
      arg2_11(arg1_21);
      return;
    }
    var value_15 = rh.parseXML(arg2_12);
    if (value_15 && value_15.procpoll) {
      var value_16 = {};
      value_16.load = value_15.procpoll.load;
      value_16.memory = {};
      var value_17 = value_15.procpoll.memory.split("\n");
      for (var value_18 = 0; value_18 < value_17.length; value_18++) {
        var value_19 = value_17[value_18].match(/^(.+):\s+(\d+)/);
        if (value_19) {
          value_16.memory[value_19[1]] = parseInt(value_19[2]);
        }
      }
      var items_2 = [];
      value_17 = value_15.procpoll.procs.split("\n");
      value_17.shift();
      for (var value_18 = 0; value_18 < value_17.length; value_18++) {
        var value_19 = value_17[value_18].match(/\s*(\S+)\s+(\S+)\s+(\S+)/);
        if (value_19) {
          items_2.push({
            pid: parseInt(value_19[1]),
            name: value_19[2],
            rss: parseInt(value_19[3]),
            cpu: -1
          });
        }
      }
      value_17 = value_15.procpoll.cpu.split("\n");
      value_17.shift();
      for (var value_18 = 0; value_18 < value_17.length; value_18++) {
        var value_19 = value_17[value_18].match(/\s*(\S+)\s+(\S+)\s+(\S+)/);
        if (value_19) {
          var value_20 = sift({
            pid: parseInt(value_19[1])
          }, items_2);
          if (value_20[0]) {
            value_20[0].cpu = parseFloat(value_19[3]);
          } else {
            logger.warn("procpoll parse error, unmatched pid " + value_17[value_18]);
          }
        }
      }
      value_16.procs = items_2;
      arg2_11(null, value_16);
    } else {
      arg2_11(new Error("procpoll xml result was not parsable: " + arg2_12));
    }
  });
};
var ProcPollAsync = exports.ProcPollAsync = Promise.promisify(ProcPoll);
router.get("", rh.requireAuth("/sysman-readonly"), function (req_2, res_2) {
  var CMD_2 = req_2.query.CMD;
  var IP_2 = req_2.query.IP;
  var items_3 = ["help", "version", "status", "sysinfo"];
  if (CMD_2 && items_3.indexOf(CMD_2.toLowerCase()) == -1) {
    res_2.status(400).send({
      error: "Only " + items_3 + " supported with GET"
    });
    return;
  }
  exports.Request({
    ip: IP_2,
    command: CMD_2,
    timeout: 5000
  }, function (arg1_22, arg2_13) {
    if (arg1_22) {
      res_2.status(500).send({
        error: "Error in sysman: " + arg1_22
      });
      return;
    }
    var value_21 = arg2_13.split(/\n/);
    value_21.pop();
    res_2.send({
      result: value_21
    });
  });
});
router.post("", rh.requireAuth("/sysman"), function (req_3, res_3) {
  var cmd_2 = req_3.body.cmd;
  var ip_2 = req_3.body.ip;
  var value_22 = req_3.body.timeout || 5000;
  exports.Request({
    ip: ip_2,
    command: cmd_2,
    timeout: value_22
  }, function (arg1_23, arg2_14) {
    if (arg1_23) {
      res_3.status(500).send({
        error: "Error in sysman: " + arg1_23
      });
      return;
    }
    var value_23 = arg2_14.split(/\n/);
    value_23.pop();
    res_3.send({
      result: value_23
    });
  });
});
router.get("/sysinfo", rh.requireAuth("/sysman-readonly"), function (req_4, res_4) {
  var IP_3 = req_4.query.IP;
  exports.SysInfoAsync({
    ip: IP_3
  }).then(function (arg1_24) {
    res_4.send(arg1_24);
  }).catch(function (error_4) {
    res_4.status(500).send({
      error: error_4.message
    });
  });
});
router.get("/procpoll", rh.requireAuth("/sysman-readonly"), function (req_5, res_5) {
  var IP_4 = req_5.query.IP;
  var value_24 = null;
  var SUBSCRIPTIONCLIENT_2 = req_5.query.SUBSCRIPTIONCLIENT;
  if (SUBSCRIPTIONCLIENT_2) {
    var value_24 = ev.addSubscription({
      route: req_5.baseUrl + req_5.path,
      url: req_5.originalUrl
    });
    var subscriptionId_2 = value_24.initSubscription(req_5);
    var value_25 = 10000;
    if (req_5.query.RATE) value_25 = req_5.query.RATE * 1000;
    if (value_25 < 1000) value_25 = 1000;
    var value_26 = null;
    value_24.on("start", function () {
      logger.info("Starting procpoll subscription");
      exports.ProcPollAsync({
        ip: IP_4
      }).then(function (arg1_25) {
        value_24.emitToClient(arg1_25);
      });
      value_26 = setInterval(function () {
        exports.ProcPollAsync({
          ip: IP_4
        }).then(function (arg1_26) {
          value_24.emitToClient(arg1_26);
        });
      }, value_25);
    });
    value_24.on("end", function () {
      logger.info("Ending procpoll subscription");
      clearInterval(value_26);
      value_26 = null;
    });
    value_24.init(SUBSCRIPTIONCLIENT_2);
    res_5.send({
      subscriptionId: subscriptionId_2
    });
  } else {
    exports.ProcPollAsync({
      ip: IP_4
    }).then(function (arg1_27) {
      res_5.send(arg1_27);
    }).catch(function (error_5) {
      res_5.status(500).send({
        error: error_5.message
      });
    });
  }
});
router.get("/procpoll/html", function (req_6, res_6) {
  res_6.locals.query = req_6.query;
  res_6.render("procpoll", {
    open: "<*",
    close: "*>"
  });
});
router.get("/package_versions", rh.requireAuth("/sysman-readonly"), function (req_7, res_7) {
  var IP_5 = req_7.query.IP;
  exports.Versions({
    ip: IP_5,
    timeout: 5000
  }, function (arg1_28, arg2_15) {
    if (arg1_28) res_7.status(500).send({
      error: arg1_28
    }); else res_7.send(arg2_15);
  });
});
router.post("/ntp", rh.requireAuth("/sysman"), function (req_8, res_8) {
  var ip_3 = req_8.body.ip;
  var cmd_3 = req_8.body.cmd;
  var items_4 = ["start", "stop", "restart"];
  if (cmd_3 && items_4.indexOf(cmd_3.toLowerCase()) == -1) {
    res_8.status(400).send({
      error: "cmd must be one of: " + items_4
    });
    return;
  }
  exports.Request({
    ip: ip_3,
    command: "ntp " + cmd_3,
    timeout: 5000
  }, function (arg1_29, arg2_16) {
    if (arg1_29) {
      res_8.status(500).send({
        error: "Error in sysman: " + arg1_29
      });
      return;
    }
    res_8.send({
      result: arg2_16
    });
  });
});
router.get("/ntp/config", rh.requireAuth("/sysman-readonly"), function (req_9, res_9) {
  var IP_6 = req_9.query.IP;
  exports.Request({
    ip: IP_6,
    command: "ntp config",
    timeout: 5000
  }, function (arg1_30, arg2_17) {
    if (arg1_30) {
      res_9.status(500).send({
        error: "Error in sysman: " + arg1_30
      });
      return;
    }
    res_9.send({
      result: arg2_17.trim()
    });
  });
});
router.put("/ntp/config", rh.requireAuth("/sysman"), function (req_10, res_10) {
  var ip_4 = req_10.body.ip;
  var method_2 = req_10.body.method;
  var address_2 = req_10.body.address;
  if (method_2 == "client" && address_2) method_2 += " " + address_2;
  exports.Request({
    ip: ip_4,
    command: "ntp config " + method_2,
    timeout: 5000
  }, function (arg1_31, arg2_18) {
    if (arg1_31) {
      res_10.status(500).send({
        error: "Error in sysman: " + arg1_31
      });
      return;
    }
    res_10.send({
      result: arg2_18.trim()
    });
  });
});
router.get("/date", rh.requireAuth("/sysman-readonly"), function (req_11, res_11) {
  var IP_7 = req_11.query.IP;
  var Date_2 = new Date();
  asyncRequest({
    ip: IP_7,
    command: "date"
  }).then(function (arg1_32) {
    var value_27 = arg1_32.match(/(\d+)\/(\d+)\/(\d+)/);
    Date_2.setMonth(Number(value_27[1]) - 1);
    Date_2.setDate(Number(value_27[2]));
    Date_2.setFullYear(Number(value_27[3]));
    return asyncRequest({
      ip: IP_7,
      command: "time"
    });
  }).then(function (arg1_33) {
    var value_28 = arg1_33.match(/(\d+):(\d+):(\d+)/);
    Date_2.setHours(Number(value_28[1]));
    Date_2.setMinutes(Number(value_28[2]));
    Date_2.setSeconds(Number(value_28[3]));
    Date_2.setMilliseconds(0);
    res_11.send({
      date: Date_2.toJSON()
    });
  }).catch(function (error_6) {
    res_11.status(500).send({
      error: "Error getting date or time: " + error_6
    });
  });
});
router.put("/date", rh.requireAuth("/sysman"), function (req_12, res_12) {
  var ip_5 = req_12.body.ip;
  var Date_3 = new Date(req_12.body.date);
  if (isNaN(Date_3)) {
    res_12.status(400).send({
      error: "Date of " + req_12.body.date + " needs to be an ISO8601 date."
    });
    return;
  }
  var value_29 = Date_3.getMonth() + 1 + "/" + Date_3.getDate() + "/" + Date_3.getFullYear();
  var value_30 = Date_3.toTimeString().substring(0, 8);
  asyncRequest({
    ip: ip_5,
    command: "date " + value_29
  }).then(function (arg1_34) {
    return asyncRequest({
      ip: ip_5,
      command: "time " + value_30
    });
  }).then(function (arg1_35) {
    res_12.send({
      result: "success"
    });
  }).catch(function (error_7) {
    res_12.status(500).send({
      error: "Error setting date or time: " + error_7
    });
  });
});
function isInterfaceUp(arg1_36, arg2_19) {
  return asyncRequest({
    ip: arg1_36,
    command: "net iface " + arg2_19 + " real"
  }).then(function (arg1_37) {
    let value_31 = parseStatus(arg1_37);
    if (arg1_36 && value_31.address != arg1_36) return false;
    if (value_31.up == "1") return true;
    return false;
  });
}
router.get("/isinterfaceup/:iface", rh.requireAuth("/sysman-readonly"), function (req_13, res_13) {
  var IP_8 = req_13.query.IP;
  var iface_2 = req_13.params.iface;
  isInterfaceUp(IP_8, iface_2).then(function (arg1_38) {
    res_13.send({
      result: arg1_38
    });
  });
});
router.get("/hostname", rh.requireAuth("/sysman-readonly"), function (req_14, res_14) {
  var IP_9 = req_14.query.IP;
  exports.Request({
    ip: IP_9,
    command: "net hostname",
    timeout: 5000
  }, function (arg1_39, arg2_20) {
    if (arg1_39) {
      res_14.status(500).send({
        error: "Error in sysman: " + arg1_39
      });
      return;
    }
    res_14.send({
      hostname: arg2_20.trim()
    });
  });
});
router.put("/hostname", rh.requireAuth("/sysman"), function (req_15, res_15) {
  var ip_6 = req_15.body.ip;
  var hostname_2 = req_15.body.hostname;
  if (!(/^[\w\-]+$/).test(hostname_2)) {
    res_15.status(400).send({
      error: "hostname must contain only letters, digits, _ or -"
    });
    return;
  }
  asyncRequest({
    ip: ip_6,
    command: "net hostname " + hostname_2
  }).then(function (arg1_40) {
    return asyncRequest({
      ip: ip_6,
      command: "net save"
    });
  }).then(function (arg1_41) {
    return asyncRequest({
      ip: ip_6,
      command: "net apply"
    });
  }).then(function (arg1_42) {
    res_15.send({
      result: "success"
    });
  }).catch(function (error_8) {
    res_15.status(500).send({
      error: "Error setting hostname: " + error_8
    });
  });
});
var lastScanResults = [];
function scanWlan(arg1_43, arg2_21) {
  return asyncRequest({
    ip: arg1_43,
    command: "net iface " + arg2_21 + " list_aps"
  }).then(function (arg1_44) {
    if (arg1_44.indexOf("ERROR:") != -1) {
      logger.info("Retrying scan for wifi access points");
      return false;
    }
    if (arg1_44.indexOf("No scan results") != -1) {
      return false;
    }
    logger.info("got ap_list results", arg1_44);
    var value_32 = rh.parseXML(arg1_44);
    lastScanResults = {
      ip: arg1_43,
      results: parseAPList(_.values(value_32.cells))
    };
    return true;
  });
}
var scanningInProgress = false;
router.get("/network/:wlanId/scan", rh.requireAuth("/sysman-readonly"), function (req_16, res_16) {
  var IP_10 = req_16.query.IP;
  var items_5 = [];
  if (scanningInProgress) {
    logger.info("scan in progress; waiting for results");
    rh.pollPromise(function () {
      return scanningInProgress;
    }, 500, 15000).then(function () {
      if (lastScanResults && lastScanResults.ip && lastScanResults.ip == IP_10) {
        res_16.send(lastScanResults.results);
      } else {
        res_16.send([]);
      }
    }).catch(function (error_9) {
      res_16.status(400).send({
        error: error_9.message,
        details: error_9.stack
      });
    });
    return;
  }
  scanningInProgress = true;
  var value_33 = false;
  getNetIfaceStatuses(IP_10, true).then(function (arg1_45) {
    var items_6 = [];
    if (arg1_45[req_16.params.wlanId]) {
      if (arg1_45[req_16.params.wlanId].up == "0") {
        logger.info("bringing up wlan0 to scan for wireless access points");
        return asyncRequest({
          ip: IP_10,
          command: "net iface " + req_16.params.wlanId + " up 0"
        }).then(function () {
          return asyncRequest({
            ip: IP_10,
            command: "net iface " + req_16.params.wlanId + " up 1"
          });
        }).then(function () {
          logger.info("waiting for wlan0 to come up");
          return rh.pollPromise(function () {
            return isInterfaceUp(IP_10, req_16.params.wlanId);
          }, 1000, 15000);
        });
      } else {
        logger.info("wlan0 already up.");
        value_33 = true;
        return;
      }
    } else {
      throw new Error("No interface " + req_16.params.wlanId);
    }
  }).then(function () {
    return rh.pollPromise(function () {
      console.log("scanning...");
      return scanWlan(IP_10, req_16.params.wlanId);
    }, 2000, 15000);
  }).then(function () {
    if (!value_33) {
      logger.info("bringing wlan0 down");
      return asyncRequest({
        ip: IP_10,
        command: "net iface " + req_16.params.wlanId + " up 0"
      });
    }
  }).then(function () {
    res_16.send(lastScanResults.results);
    scanningInProgress = false;
  }).catch(function (error_10) {
    scanningInProgress = false;
    res_16.status(400).send({
      error: error_10.message,
      details: error_10.stack
    });
  });
});
function parseAPList(arg1_46) {
  var items_7 = [];
  _.each(arg1_46, function (arg1_47, arg2_22) {
    var value_34 = {};
    value_34.essid = arg1_47.ESSID;
    var value_35 = arg1_47.Frequency.match(/(\d.\d+\s\w+)/) || ["", "Unknown"];
    var value_36 = arg1_47.Frequency.match(/\(Channel\s(\d+)\)/) || ["", "Unknown"];
    value_34.freq = value_35[1];
    value_34.channel = value_36[1];
    value_34.quality = arg1_47.Quality;
    value_34.signal = arg1_47.Signal_level;
    value_34.enc = arg1_47.Encryption_key == "off" ? "None" : "WEP";
    var value_37 = JSON.stringify(arg1_47.IE);
    if (value_37) {
      var value_38 = value_37.match(/IEEE 802.11i\/(WPA2) Version 1/);
      if (value_38) value_34.enc = "WPA2";
      var value_38 = value_37.match(/WPA Version 1/);
      if (value_38) value_34.enc = "WPA";
    }
    items_7.push(value_34);
  });
  return items_7;
}
function parseStatus(arg1_48) {
  var value_39 = {};
  var value_40 = arg1_48.split(/\n/);
  _.each(value_40, function (arg1_49) {
    var value_41 = arg1_49.split(/=/);
    if (value_41[0]) value_39[value_41[0]] = value_41[1];
  });
  return value_39;
}
function getNetIfaceStatuses(arg1_50, arg2_23) {
  return asyncRequest({
    ip: arg1_50,
    command: "net iface"
  }).then(function (arg1_51) {
    arg1_51 = arg1_51.split(/\n/);
    arg1_51.pop();
    var value_42 = "";
    if (arg2_23) value_42 = " real";
    return Promise.map(arg1_51, function (arg1_52) {
      return asyncRequest({
        ip: arg1_50,
        command: "net iface " + arg1_52 + value_42
      });
    });
  }).then(function (arg1_53) {
    var value_43 = {};
    _.each(arg1_53, function (arg1_54) {
      var value_44 = parseStatus(arg1_54);
      value_43[value_44.name] = value_44;
    });
    return value_43;
  }).then(function (arg1_55) {
    return asyncRequest({
      ip: arg1_50,
      command: "net iface wlan0 ap"
    }).then(function (arg1_56) {
      var value_45 = arg1_56.split(/\n/);
      var value_46 = value_45[0];
      console.log(value_46);
      while (true) {
        var value_47 = value_46.match(/^(.+?)=\"(.+?)\"\s*/);
        console.log(JSON.stringify(value_47));
        if (value_47) {
          var value_48 = value_47[1];
          if (value_48 == "type") value_48 = "enc";
          arg1_55.wlan0[value_48] = value_47[2];
          value_46 = value_46.slice(value_47[0].length);
        } else {
          break;
        }
      }
      console.log(JSON.stringify(arg1_55));
      return arg1_55;
    });
  });
}
function getStatus(arg1_57, arg2_24) {
  return asyncRequest({
    ip: arg1_57,
    command: "status"
  }).then(function (arg1_58) {
    var value_49 = arg1_58.split("\n");
    value_49.shift();
    value_49.pop();
    var value_50 = {};
    value_49.forEach(function (arg1_59) {
      var value_51 = arg1_59.match(/(\S+)\s+(\S+)/);
      value_50[value_51[1]] = value_51[2];
    });
    if (arg2_24) {
      return value_50[arg2_24];
    } else {
      return value_50;
    }
  });
}
router.get("/status", rh.requireAuth("/sysman-readonly"), function (req_17, res_17) {
  var SERVICE_2 = req_17.query.SERVICE;
  var IP_11 = req_17.query.IP;
  getStatus(IP_11, SERVICE_2).then(function (arg1_60) {
    res_17.send(arg1_60);
  }).catch(function (error_11) {
    res_17.status(500).send({
      error: error_11
    });
  });
});
router.post("/status", rh.requireAuth("/sysman"), function (req_18, res_18) {
  var service_2 = req_18.body.service;
  var value_52 = req_18.body.enable ? "enable" : "disable";
  var ip_7 = req_18.body.ip;
  asyncRequest({
    ip: ip_7,
    command: value_52 + " " + service_2
  }).then(function (arg1_61) {
    res_18.send({
      result: arg1_61
    });
  }).catch(function (error_12) {
    res_18.status(500).send({
      error: error_12
    });
  });
});
router.get("/log", rh.requireAuth("/sysman-readonly"), function (req_19, res_19) {
  var IP_12 = req_19.query.IP;
  var value_53 = "log";
  if (req_19.query.LOGGER) value_53 += " " + req_19.query.LOGGER;
  asyncRequest({
    ip: IP_12,
    command: value_53
  }).then(function (arg1_62) {
    var value_54 = arg1_62.split("\n");
    if (!req_19.query.LOGGER) value_54.shift();
    value_54.pop();
    var items_8 = [];
    value_54.forEach(function (arg1_63) {
      var value_55 = arg1_63.match(/(\S+)\s+(\S+)\s+(\S+)\s+(\S+)\s*(\S*)\s*(\S*)/);
      if (value_55 && (!req_19.query.LOGGER || value_55[1] == req_19.query.LOGGER)) {
        items_8.push({
          logger: value_55[1],
          type: value_55[2],
          level: value_55[3],
          status: value_55[4],
          appender: value_55[5],
          destination: value_55[6]
        });
      }
    });
    res_19.send(items_8);
  }).catch(function (error_13) {
    res_19.status(500).send({
      error: error_13
    });
  });
});
router.post("/log", rh.requireAuth("/sysman"), function (req_20, res_20) {
  var ip_8 = req_20.body.ip;
  var value_56 = "log " + req_20.body.logger + " " + req_20.body.level;
  asyncRequest({
    ip: ip_8,
    command: value_56
  }).then(function (arg1_64) {
    res_20.send({
      result: arg1_64
    });
  }).catch(function (error_14) {
    res_20.status(500).send({
      error: error_14
    });
  });
});
router.get("/snapshot", rh.requireAuth("/sysman"), function (req_21, res_21) {
  var optionalParam = rh.getOptionalParam(req_21.query, "PRESERVE", "boolean");
  var optionalQueryParam = rh.getOptionalQueryParam(req_21.query.IP, "");
  var value_57;
  var value_58 = false;
  var value_59 = "snapshot";
  if (optionalQueryParam) {
    logger.info("Cleaning up /var/log/debug to ensure there's space to generate a snapshot...");
    fs.readdir("/var/log/debug", (arg1_65, arg2_25) => {
      for (const value_60 of arg2_25) {
        if (value_60.indexOf("snapshot") != -1) {
          logger.info("- Removing " + value_60);
          fs.remove(Path.join("/var/log/debug", value_60), arg1_66 => {
            if (arg1_66) logger.info("error deleting: " + arg1_66);
          });
        }
      }
    });
    value_59 = "snapshot copy-to-master";
  }
  logger.info("Generating snapshot...");
  var optionalParam_2 = rh.getOptionalParam(req_21.query, "TIMEOUT", function (arg1_67) {
    if (isNaN(Number(arg1_67))) return; else return Number(arg1_67) * 1000;
  });
  if (!optionalParam_2) optionalParam_2 = 300000;
  let callback_6 = function (arg1_68) {
    value_58 = true;
    if (arg1_68) {
      logger.warn(" - " + JSON.stringify(arg1_68));
    }
    if (value_57 && !optionalParam) {
      fs.removeSync(value_57);
      fs.removeSync(Path.join("/mnt/internal/snapshot", Path.basename(value_57)));
    }
  };
  res_21.once("finish", callback_6);
  res_21.once("close", callback_6);
  req_21.once("abort", callback_6);
  res_21.on("error", callback_6);
  asyncRequest({
    command: value_59,
    ip: optionalQueryParam,
    timeout: optionalParam_2
  }).then(function (arg1_69) {
    logger.info("got snapshot" + arg1_69);
    value_57 = arg1_69.trim();
    if (optionalQueryParam) {
      value_57 = "/var/log/debug/" + Path.basename(value_57);
    }
    return fs.statAsync(value_57);
  }).then(function (arg1_70) {
    logger.info("Got snapshot " + value_57 + ", size is " + arg1_70.size);
    if (value_58) {
      return Promise.reject("Aborted.");
    }
    res_21.setHeader("Content-Disposition", "attachment; filename=" + Path.basename(value_57));
    res_21.setHeader("Content-Type", "application/zip");
    var value_61 = fs.createReadStream(value_57);
    value_61.on("end", callback_6);
    value_61.on("error", callback_6);
    value_61.pipe(res_21);
  }).catch(function (error_15) {
    logger.error("Exception during snapshot: " + error_15);
    res_21.status(500).send({
      error: error_15
    });
    callback_6();
  });
});
function download_tcpdump(arg1_71) {
  var value_62 = Path.join("/var/log", arg1_71);
  if (process.platform == "darwin") value_62 = Path.join("/tmp", arg1_71);
  return new Promise(function (resolve_4, reject_4) {
    var value_63 = request.get("https://s3.amazonaws.com/control4-tcpdump/" + arg1_71).pipe(fs.createWriteStream(value_62));
    value_63.on("finish", function () {
      logger.info("Downloaded " + arg1_71 + " to " + value_62);
      resolve_4();
    });
  }).catch(function (error_16) {
    res.status(500).send({
      error: "Filesystem error with " + req.params.filename,
      detail: error_16.toString()
    });
    reject();
  }).then(function () {
    var value_64 = "cd /var/log; dpkg -i " + arg1_71;
    if (process.platform == "darwin") value_64 = "scp /tmp/" + arg1_71 + " root@" + config.get("ip") + ":/var/log;" + " ssh root@" + config.get("ip") + " \"" + value_64 + "\"";
    return child_process.execAsync(value_64);
  });
}
router.get("/tcpdump", rh.requireAuth("/sysman"), function (req_22, res_22) {
  var ARGS_2 = req_22.query.ARGS;
  var value_65 = null;
  return Promise.resolve().then(function () {
    if (!fs.existsSync("/sbin/tcpdump")) {
      logger.info("/sbin/tcpdump not found.  Installing tcpdump.");
      var value_66 = "uname -a";
      if (process.platform == "darwin") value_66 = "ssh root@" + config.get("ip") + " \"" + value_66 + "\"";
      return child_process.execAsync(value_66).then(function (arg1_72) {
        var value_67;
        logger.info("tcpdump install: Found kernel version " + arg1_72);
        if (arg1_72.indexOf("3.16.38") != -1 && arg1_72.indexOf("-800-") != -1) {
          logger.info("tcpdump install: using tcpdump_4.3.0_i586v3.deb");
          return download_tcpdump("tcpdump_4.3.0_i586v3.deb");
        } else if (arg1_72.indexOf("-800-") != -1) {
          logger.info("tcpdump install: using tcpdump_4.3.0_i586v3.deb");
          return download_tcpdump("tcpdump_4.3.0_i386v2.deb");
        } else {
          logger.info("tcpdump install: using tcpdump_4.3.0_i386v2.deb");
          return download_tcpdump("tcpdump_4.3.0_i586v3.deb");
        }
      });
    }
  }).then(function (arg1_73) {
    res_22.once("close", function () {
      if (value_65 && value_65.kill) {
        value_65.kill("SIGINT");
        value_65.kill();
      }
    });
    req_22.once("abort", function () {
      if (value_65 && value_65.kill) {
        value_65.kill("SIGINT");
        value_65.kill();
      }
    });
    var value_68 = null;
    var SUBSCRIPTIONCLIENT_3 = req_22.query.SUBSCRIPTIONCLIENT;
    if (SUBSCRIPTIONCLIENT_3) {
      var value_68 = ev.addSubscription({
        route: req_22.baseUrl + req_22.path,
        url: req_22.originalUrl
      });
      var subscriptionId_3 = value_68.initSubscription(req_22);
      value_68.on("end", function () {
        if (value_65 && value_65.kill) {
          value_65.kill("SIGINT");
          value_65.kill();
        }
      });
      value_68.on("start", function (arg1_74) {
        if (arg1_74 && arg1_74.args) {
          ARGS_2 = arg1_74.args;
        }
        ARGS_2 = ARGS_2 + " -w /var/log/tcpdump.cap";
        ARGS_2 = ARGS_2.split(" ");
        var value_70 = "/sbin/tcpdump";
        if (process.platform == "darwin") {
          var value_71 = "/usr/bin/ssh";
          var items_9 = ["root@" + config.get("ip"), "\"" + value_70 + " " + ARGS_2.join(" ") + "\""];
          value_70 = value_71;
          ARGS_2 = items_9;
        }
        value_65 = child_process.spawn(value_70, ARGS_2, {
          stdio: "ignore"
        });
      });
      value_68.init(SUBSCRIPTIONCLIENT_3);
      res_22.send({
        subscriptionId: subscriptionId_3
      });
    } else {
      res_22.setHeader("Content-Disposition", "attachment; filename=\"tcpdump.cap\"");
      var value_69 = fs.createReadStream("/var/log/tcpdump.cap");
      value_69.pipe(res_22);
    }
  });
});
router.get("/tcpdump/html", rh.requireAuth("/sysman-readonly"), function (req_23, res_23) {
  res_23.locals.query = req_23.query;
  res_23.render("tcpdump", {
    title: "tcpdump",
    open: "<*",
    close: "*>"
  });
});
router.get("/network", rh.requireAuth("/sysman-readonly"), function (req_24, res_24) {
  var IP_13 = req_24.query.IP;
  var value_72 = rh.stringToBoolean(req_24.query.ISREAL);
  var value_73 = {};
  asyncRequest({
    ip: IP_13,
    command: "net real"
  }).then(function (arg1_75) {
    var value_74 = arg1_75.split(/\n/);
    value_74.pop();
    _.each(value_74, function (arg1_76) {
      var value_75 = arg1_76.split(/=/);
      value_73[value_75[0]] = value_75[1];
    });
  }).then(function () {
    return getNetIfaceStatuses(IP_13, value_72);
  }).then(function (arg1_77) {
    var items_10 = [];
    _.each(arg1_77, function (arg1_78) {
      if (arg1_78.enabled == "1") {
        arg1_78.ns1 = value_73.nameserver1;
        arg1_78.ns2 = value_73.nameserver2;
        arg1_78.ns3 = value_73.nameserver3;
        arg1_78.nstype = value_73.nstype;
        arg1_78.hostname = value_73.hostname;
        arg1_78.domain = value_73.domain;
      }
      items_10.push(arg1_78);
    });
    return items_10;
  }).then(function (arg1_79) {
    res_24.send(arg1_79);
  }).catch(function (error_17) {
    res_24.status(400).send({
      error: error_17.message
    });
  });
});
function assertIPV4(arg1_80) {
  var value_76 = arg1_80.split(".");
  if (value_76.length === 4) {
    return value_76.every(function (arg1_81) {
      return parseInt(arg1_81, 10) >= 0 && parseInt(arg1_81, 10) <= 255;
    });
  }
  throw new Error("Address " + arg1_80 + " not an IPv4 formatted address.");
}
var bCancelWirelessTest = false;
var bTesting = false;
function cancelWirelessTest() {
  return new Promise(function (resolve_5, reject_5) {
    if (bTesting) bCancelWirelessTest = true; else resolve_5();
    var value_77 = 0;
    var value_78 = setInterval(function () {
      console.log(value_77);
      value_77++;
      if (bTesting == false) {
        clearInterval(value_78);
        resolve_5();
      }
      if (value_77 > 60) {
        clearInterval(value_78);
        throw new Error("Timeout expired waiting to cancel wireless test.");
      }
    }, 1000);
  });
}
function wlanStatusRetryError() {}
wlanStatusRetryError.prototype = Object.create(Error.prototype);
function getWlanStatusRetry(arg1_82) {
  arg1_82 = arg1_82 || ({});
  var ip_9 = arg1_82.ip;
  var value_79 = arg1_82.retries || 5;
  var value_80 = arg1_82.retrycount || 0;
  var value_81 = arg1_82.delay || 1000;
  var testCallback_2 = arg1_82.testCallback;
  var errorMsg_2 = arg1_82.errorMsg;
  return getNetIfaceStatuses(ip_9, true).then(function (arg1_83) {
    if (testCallback_2(arg1_83)) return arg1_83; else throw new wlanStatusRetryError();
  }).catch(wlanStatusRetryError, function (error_18) {
    if (value_80 < value_79) {
      return Promise.delay(value_81).then(function () {
        return getWlanStatusRetry({
          ip: ip_9,
          retries: value_79,
          retrycount: value_80 + 1,
          delay: value_81,
          testCallback: testCallback_2,
          errorMsg: errorMsg_2
        });
      });
    } else {
      throw new Error(errorMsg_2);
    }
  });
}
router.post("/network/cancelTest", rh.requireAuth("/sysman-readonly"), function (req_25, res_25) {
  var optionalParam_3 = rh.getOptionalParam(req_25.body, "cancel", "boolean");
  if (optionalParam_3 && bTesting) {
    cancelWirelessTest().then(function () {
      res_25.send({});
    }).catch(function (error_19) {
      res_25.status(400).send({
        error: "Unable to cancel test: " + error_19.message
      });
    });
  } else {
    res_25.send({});
  }
});
router.post("/network", rh.requireAuth("/sysman-readonly"), function (req_26, res_26) {
  var ip_10 = req_26.body.ip;
  var settings_2 = req_26.body.settings;
  var optionalParam_4 = rh.getOptionalParam(req_26.body, "save", "boolean");
  var optionalParam_5 = rh.getOptionalParam(req_26.body, "test", "boolean");
  var value_82 = false;
  if (settings_2.name == "wlan0") value_82 = true;
  if (!value_82 && optionalParam_5) {
    res_26.status(400).send({
      error: "Can't test wired settings yet."
    });
    return;
  }
  if (optionalParam_4 && optionalParam_5) {
    res_26.status(400).send({
      error: "Can't save and test at the same time."
    });
    return;
  }
  cancelWirelessTest().then(function () {
    return getNetIfaceStatuses(ip_10, true);
  }).then(function (arg1_84) {
    var items_11 = [];
    if (optionalParam_5 && settings_2.name == "wlan0" && arg1_84.wlan0.up == "1") {
      throw new Error("The wireless settings cannot be tested.  A wireless connection is already established.");
    }
    if (optionalParam_5 && value_82) {
      items_11.push("net save /etc/network/testwificonf.bac");
      items_11.push(("net iface {0} up 0").format(settings_2.name));
    }
    if (settings_2.hasOwnProperty("type")) items_11.push(("net iface {0} {1}").format(settings_2.name, settings_2.type));
    var value_83 = settings_2.address || "";
    var value_84 = settings_2.gateway || "";
    var value_85 = settings_2.netmask || "";
    if (value_83 != "") assertIPV4(value_83);
    if (value_84 != "") assertIPV4(value_84);
    if (value_85 != "") assertIPV4(value_85);
    items_11.push(("net iface {0} address {1}").format(settings_2.name, value_83));
    items_11.push(("net iface {0} netmask {1}").format(settings_2.name, value_85));
    items_11.push(("net iface {0} gateway {1}").format(settings_2.name, value_84));
    items_11.push(("net iface {0} enable").format(settings_2.name));
    items_11.push(("net nstype {0}").format(settings_2.nstype));
    var value_86 = settings_2.ns1 || "";
    var value_87 = settings_2.ns2 || "";
    var value_88 = settings_2.ns3 || "";
    if (settings_2.hasOwnProperty("ns1")) items_11.push(("net nameserver1 {0}").format(value_86.length > 0 ? value_86 : "nul"));
    if (settings_2.hasOwnProperty("ns2")) items_11.push(("net nameserver2 {0}").format(value_87.length > 0 ? value_87 : "nul"));
    if (settings_2.hasOwnProperty("ns3")) items_11.push(("net nameserver3 {0}").format(value_88.length > 0 ? value_88 : "nul"));
    if (settings_2.hasOwnProperty("domain")) items_11.push(("net domain {0}").format(settings_2.domain));
    if (value_82 && settings_2.essid != "") {
      var value_89 = settings_2.key || "";
      var value_90 = "";
      if (settings_2.enc == "WPA2") value_90 = "tkip+aes";
      if (settings_2.enc == "WPA") value_90 = "tkip+aes";
      if (settings_2.enc == "WEP") {
        if (settings_2.key.length == 10) value_90 = "wep64"; else if (settings_2.key.length == 26) value_90 = "wep128"; else throw new Error("Bad Key Length for WEP encryption. Expecting 10 or 26 HEX characters");
      }
      var value_91 = ("net iface wlan0 ap \"{0}\"").format(settings_2.essid);
      if (value_90) value_91 = value_91 + (" {0} \"{1}\"").format(value_90, value_89); else value_91 = value_91 + " \"\"";
      items_11.push(value_91);
      if (!optionalParam_5) items_11.push("net save \"/etc/network/" + settings_2.essid + ".xml\"");
    }
    if (optionalParam_4) {
      if (value_82) {
        items_11.push("net iface eth0 disable");
      } else items_11.push("net iface wlan0 disable");
      items_11.push("net save");
    }
    items_11.push("net apply");
    if (optionalParam_5) {
      items_11.push(("net iface {0} up 1").format(settings_2.name));
    } else {
      res_26.send({});
    }
    return Promise.each(items_11, function (arg1_85) {
      return asyncRequest({
        ip: ip_10,
        command: arg1_85
      });
    });
  }).then(function (arg1_86) {
    if (optionalParam_5) {
      return Promise.delay(1).then(function () {
        return getWlanStatusRetry({
          ip: ip_10,
          retries: 30,
          delay: 2000,
          errorMsg: "Unable to connect to access point.",
          testCallback: function (arg1_87) {
            if (bCancelWirelessTest) throw new Error("Wireless Test Cancelled.");
            if (arg1_87.wlan0.up == 1) {
              return true;
            }
            return false;
          }
        });
      }).then(function () {
        return getWlanStatusRetry({
          ip: ip_10,
          retries: 30,
          delay: 2000,
          errorMsg: "Wireless enabled but unable to acquire IP address.",
          testCallback: function (arg1_88) {
            if (bCancelWirelessTest) throw new Error("Wireless Test Cancelled.");
            if (arg1_88.wlan0.address && arg1_88.wlan0.address != "") {
              return true;
            }
            return false;
          }
        });
      }).then(function (arg1_89) {
        return connectAsync(null, arg1_89.wlan0.address, sysmanPortSSL).then(function (arg1_90) {
          if (arg1_90 && arg1_90.destroy) {
            closeClient(arg1_90);
          }
          logger.info("Successfully connected via new IP");
          return;
        }).then(function () {
          if (bCancelWirelessTest) throw new Error("Wireless Test Cancelled.");
          res_26.send({
            status: "success"
          });
        });
      }).catch(function (error_20) {
        res_26.status(400).send({
          error: error_20.message
        });
      }).finally(function () {
        if (optionalParam_5) {
          logger.info("Bringing down the wlan0 interface after test and restoring settings.");
          return asyncRequest({
            ip: ip_10,
            command: "net iface wlan0 up 0"
          }).then(function () {
            return asyncRequest("net load /etc/network/testwificonf.bac");
          }).then(function () {
            return asyncRequest("net apply");
          });
        }
      });
    } else {
      if (optionalParam_4) {
        return asyncRequest({
          ip: ip_10,
          command: "reboot"
        }).catch(function (error_21) {});
      }
    }
  }).catch(function (error_22) {
    bCancelWirelessTest = false;
    bTesting = false;
    res_26.status(400).send({
      error: error_22.message
    });
  });
});
router.get("/html", rh.requireAuth("/sysman-readonly"), function (req_27, res_27) {
  res_27.locals.query = req_27.query;
  res_27.render("sysman", {
    title: "System Manager",
    open: "<*",
    close: "*>"
  });
});
var udsProxyServer;
var destroyudsProxyServer;
router.post("/uds", rh.requireAuth("/director-readonly"), function (req_28, res_28) {
  var value_92 = 50200;
  var Set_2 = new Set();
  var value_93 = "/var/run/director.socket";
  if (req_28.body && req_28.body.options) value_93 = req_28.body.options;
  if (destroyudsProxyServer) destroyudsProxyServer();
  udsProxyServer = net.createServer(function (arg1_91) {
    var Socket_2 = new net.Socket();
    Socket_2.connect(value_93);
    logger.info("redirecting connections from 127.0.0.1:%d to %s", value_93);
    arg1_91.on("connect", function (arg1_92) {
      logger.info("proxuds connection #%d from %s:%d", udsProxyServer.connections, arg1_91.remoteAddress, arg1_91.remotePort);
    });
    arg1_91.on("error", function (arg1_93) {
      logger.info("proxuds error", arg1_93);
    });
    arg1_91.on("data", function (arg1_94) {
      var value_94 = Socket_2.write(arg1_94);
      if (!value_94) {
        arg1_91.pause();
      }
    });
    Socket_2.on("data", function (arg1_95) {
      var value_95 = arg1_91.write(arg1_95);
      if (!value_95) {
        Socket_2.pause();
      }
    });
    arg1_91.on("drain", function () {
      Socket_2.resume();
    });
    Socket_2.on("drain", function () {
      arg1_91.resume();
    });
    arg1_91.on("close", function (arg1_96) {
      logger.info("proxuds %s:%d - closing remote", arg1_91.remoteAddress, arg1_91.remotePort);
      Socket_2.end();
    });
    Socket_2.on("close", function (arg1_97) {
      logger.info("proxuds %s:%d - closing local", arg1_91.remoteAddress, arg1_91.remotePort);
      arg1_91.end();
    });
  });
  udsProxyServer.listen(value_92);
  udsProxyServer.on("connection", arg1_98 => {
    logger.info("proxuds %s:%d - connected", arg1_98.remoteAddress, arg1_98.remotePort);
    Set_2.add(arg1_98);
    arg1_98.on("close", arg1_99 => {
      Set_2.delete(arg1_99);
    });
  });
  destroyudsProxyServer = function (arg1_100) {
    for (const value_96 of Set_2.values()) {
      logger.info("Destroying socket.");
      value_96.destroy();
      Set_2.delete(value_96);
    }
    udsProxyServer.close(() => {
      if (arg1_100) arg1_100();
    });
  };
  res_28.send("Started");
});
router.delete("/uds", rh.requireAuth("/director-readonly"), function (req_29, res_29) {
  if (typeof destroyudsProxyServer == "function") destroyudsProxyServer(function () {
    res_29.send("Stopped");
  });
});
router.get("/uds/html", rh.requireAuth("/director-readonly"), function (req_30, res_30) {
  res_30.locals.query = req_30.query;
  res_30.render("uds", {
    title: "Debug Director",
    open: "<*",
    close: "*>"
  });
});
const allowableCommandsMap = new Map([["dmesg", {
  regex: /^dmesg\s*$/
}], ["inspector", {
  regex: /^inspector\s*$/
}], ["free", {
  regex: /^free\s*$/
}], ["df", {
  regex: /^df(\s*-B\s+\d+|\s*-\w+)*$[^;|`$()&<>]*/
}], ["psreal", {
  alternateCommand: "ps",
  regex: /^psreal(\s*\w+|\s*-\w+|\s*--\w+)*$[^;|`$()&<>]*/
}], ["ps", {
  regex: /^ps(\s*\w+|\s*-\w+|\s*--\w+)*$[^;|`$()&<>]*/
}], ["pidof", {
  regex: /^pidof\s*([\d\w\.\/]*)$[^;|`$()&<>]*/
}], ["nslookup", {
  regex: /^nslookup\s*$/
}], ["mount", {
  regex: /^mount\s*$/
}], ["uptime", {
  regex: /^uptime\s*$/
}], ["dpkg", {
  regex: /^dpkg(\s*-i\s+[\d\w\.\/]+deb|\s*-l)$[^;|`$()&<>]*/
}], ["zcat", {
  regex: /^zcat\s*([\d\w\.\/]*)$[^;|`$()&<>]*/
}], ["cat", {
  regex: /^cat\s+([\d\w\.\/\-\_]+)$[^;|`$()&<>]*/
}], ["tail", {
  regex: /^tail(\s*-\w+)*\s*([\d\w\.\/]*)$[^;|`$()&<>]*/
}], ["netstat", {
  regex: /^netstat(\s*\w+|\s*-\w+|\s*--[\w-]+)*$[^;|`$()&<>]*/
}], ["ls", {
  regex: /^ls(\s*\w+|\s*-\w+|\s*--\w+)*$[^;|`$()&<>]*/
}], ["kill", {
  regex: /^kill\s*(-d|-q|-[A-Z0-9]+)*\s+[\d]+$[^;|`$()&<>]*/
}], ["killall", {
  regex: /^killall\s*(-d|-q|-[A-Z0-9]+)\s+[\d\w\.\/]+$[^;|`$()&<>]*/
}], ["pkill", {
  regex: /^pkill\s*(-[lfnovx]+|-s\s+\d+|-P\s+\d+|-[A-Z0-9]+)*\s+("[^";|`$()&<>]+"|[\d\w\.\/\[\]\- ]+)+$[^;|`$()&<>]*/
}], ["pgrep", {
  regex: /^pgrep\s*(-[lfnoavx]+|-s\s+\d+|-P\s+\d+|-[A-Z0-9]+)*\s+("[^";|`$()&<>]+"|[\d\w\.\/\[\]\- ]+)+$[^;|`$()&<>]*/
}], ["dman", {
  regex: /^dman\s*(-\w+|\w+\s*\w+)$[^;|`$()&<>]*/
}], ["vmstat", {
  regex: /^vmstat\s*$/
}], ["iostat", {
  regex: /^iostat\s*$/
}], ["mpstat", {
  regex: /^mpstat\s*$/
}], ["top", {
  regex: /^top(\s*\w+|\s*-\w+|\s*--\w+)*$[^;|`$()&<>]*/
}], ["du", {
  regex: [/^du(\s*-\w\s*[\w\d\/\.]*)*$[^;|`$()&<>]*/, /^du\s*(-\w\s*[\w\d\/\.]*)*\s*\|\s*sort(\s*-\w+)*$[^;|`$()&<>]*/, /^du(\s*-\w+\s*[\w\d\/\.]*)*\s*\|\s*sort(\s*-\w+)*\s*\|\s*head(\s*-\w+\s*[\d\w]*)*$[^;|`$()&<>]*/]
}], ["ping", {
  regex: /^ping\s+(\s*-c\s+\d+\s*|\s*-s\s+\d+\s*|\s*-t\s+\d+\s*|\s*-I\s+\d[\w\d]+\s*|\s*-W\s+\d+\s*|\s*-w\s+\d+)*\s*([\d\w\.]+)+$[^;|`$()&<>]*/
}], ["traceroute", {
  regex: /^traceroute\s+(\s*-F\s*|\s*-l\s*|\s*-n\s*|\s*-r\s*|\s*-v\s*|\s*-f\s+\d+\s*|\s*-m\s+\d+\s*|\s*-q\s+\d+\s*|\s*-I\s+\d[\w\d]+\s*|\s*-s\s+\d[\w\d]+\s*|\s*-p\s+\d+\s*|\s*-w\s+\d+\s*|\s*-t\s+\d+\s*)*\s*([\d\w\.]+)+$[^;|`$()&<>]*/
}], ["C4_Device_Image_Updater_V2.sh", {
  regex: /^C4_Device_Image_Updater_V2\.sh --techsupport (\d+\.\d+\.\d+\.\d{6})-([a-zA-Z0-9]+) ([a-zA-Z0-9]+)$[^;|`$()&<>]*/,
  path: "/mnt/internal/patchman/"
}]]);
router.get("/ssh", rh.requireAuth("/director-readonly"), function (req_31, res_31) {
  var COMMAND_2 = req_31.query.COMMAND;
  if (req_31.locals && req_31.locals.command) {
    COMMAND_2 = req_31.locals.command;
  }
  const value_100 = COMMAND_2.split(" ")[0];
  const value_101 = allowableCommandsMap.get(value_100);
  if (!value_101) {
    const value_103 = {
      error: "Attempting to call unknown shell command: " + COMMAND_2,
      allowable: Array.from(allowableCommandsMap.keys()).join(", ")
    };
    return res_31.status(400).send(value_103);
  }
  if (COMMAND_2.includes("\n") || COMMAND_2.includes("\r")) {
    return res_31.status(400).send({
      error: "Attempting to call command containg a new line: " + COMMAND_2
    });
  }
  let value_102;
  if (Array.isArray(value_101.regex)) {
    for (let value_104 of value_101.regex) {
      value_102 = value_104.exec(COMMAND_2);
      if (value_102 && COMMAND_2 == value_102[0]) {
        break;
      }
    }
  } else {
    value_102 = value_101.regex.exec(COMMAND_2);
  }
  if (!value_102 || COMMAND_2 != value_102[0]) {
    return res_31.status(400).send({
      error: "Attempting to call invalid shell command: " + COMMAND_2
    });
  }
  if (value_101.path) {
    COMMAND_2 = value_101.path + COMMAND_2;
  }
  let COMMAND_2_2 = COMMAND_2;
  if (process.platform === "darwin") {
    COMMAND_2_2 = COMMAND_2_2.replace(/"/g, "\\\"");
    COMMAND_2_2 = "ssh root@" + config.get("ip") + " \"" + COMMAND_2_2 + "\"";
  }
  var value_97 = null;
  var SUBSCRIPTIONCLIENT_4 = req_31.query.SUBSCRIPTIONCLIENT;
  if (SUBSCRIPTIONCLIENT_4) {
    var value_97 = ev.addSubscription({
      route: req_31.baseUrl + req_31.path,
      url: req_31.originalUrl
    });
    var subscriptionId_4 = value_97.initSubscription(req_31);
    var value_98 = {};
    var items_12 = [];
    var value_99 = _.throttle(function () {
      if (items_12.length > 0) {
        var items_12_2 = items_12;
        items_12 = [];
        value_97.emitToClient(items_12_2);
      }
    }, 20, {
      leading: true,
      trailing: true
    });
    value_97.on("end", function () {
      if (value_98) {
        killSpawn(value_98.command);
        killSpawn(value_98.alternateCommand);
      }
    });
    value_97.on("start", function () {
      value_98.callback = function (arg1_101) {
        items_12.push(arg1_101.toString("utf8"));
        value_99();
      };
      value_98.command = child_process.spawn(COMMAND_2_2, [], {
        shell: true,
        detatched: true
      });
      if (value_98.callback && typeof value_98.callback == "function") {
        value_98.command.stdout.on("data", value_98.callback);
      }
      value_98.command.stderr.on("data", function (arg1_102) {
        if (arg1_102.toString().includes("not found") && value_101.alternateCommand) {
          const value_105 = COMMAND_2_2.replace(value_100, value_101.alternateCommand);
          value_98.alternateCommand = child_process.spawn(value_105, [], {
            shell: true,
            detatched: true
          });
          if (value_98.callback && typeof value_98.callback === "function") {
            value_98.alternateCommand.stdout.on("data", value_98.callback);
          }
        }
      });
    });
    value_97.init(SUBSCRIPTIONCLIENT_4);
    res_31.send({
      subscriptionId: subscriptionId_4
    });
  } else {
    const value_106 = child_process.spawn(COMMAND_2_2, [], {
      shell: true
    });
    let value_107;
    value_106.stdout.on("data", function (arg1_103) {
      res_31.write(arg1_103);
    });
    value_106.stderr.on("data", function (arg1_104) {
      logger.error("sysman stderr: " + arg1_104);
      if (arg1_104.toString().includes("not found") && value_101.alternateCommand) {
        const value_108 = COMMAND_2_2.replace(value_100, value_101.alternateCommand);
        value_107 = child_process.spawn(value_108, [], {
          shell: true
        });
        value_107.stdout.on("data", function (arg1_105) {
          res_31.write(arg1_105);
        });
        value_107.stderr.on("data", function (arg1_106) {
          logger.error("sysman stderr: " + arg1_106);
          res_31.write(arg1_106);
        });
        value_107.on("close", function (arg1_107) {
          res_31.end();
        });
      } else {
        res_31.write(arg1_104);
      }
    });
    value_106.on("close", function (arg1_108) {
      if (!value_101.alternateCommand || arg1_108 === 0) {
        res_31.end();
      }
    });
    req_31.once("abort", function () {
      killSpawn(value_106);
      killSpawn(value_107);
    });
    req_31.once("close", function (arg1_109) {
      killSpawn(value_106);
      killSpawn(value_107);
    });
    res_31.header({
      "content-type": "text/plain"
    });
  }
});
const killSpawn = arg1_110 => {
  if (arg1_110) {
    try {
      child_process.execSync("pkill -9 -P " + arg1_110.pid);
    } catch (error_23) {} finally {
      arg1_110.kill();
    }
  }
};
router.get("/ssh/html", rh.requireAuth("/director-readonly"), function (req_32, res_32) {
  var COMMAND_3 = req_32.query.COMMAND;
  if (_.endsWith(req_32.path, "/html")) {
    res_32.locals.query = req_32.query;
    res_32.locals.command = COMMAND_3;
    res_32.render("sshcommand", {
      title: COMMAND_3,
      open: "<*",
      close: "*>"
    });
    return;
  }
  if (!_.endsWith(req_32.path, "ssh")) {
    res_32.end();
    return;
  }
});
router.get("/support_scripts", rh.requireAuth("/director-readonly"), rh.parseQ, async function (req_33, res_33) {
  try {
    const value_109 = await getSupportScripts();
    res_33.send(filterScripts(value_109, req_33.locals.fl));
  } catch (error_24) {
    res_33.status(500).send({
      error: error_24.message
    });
  }
});
router.get("/support_scripts/:id([0-9]+)", rh.requireAuth("/director-readonly"), rh.parseQ, async function (req_34, res_34) {
  let value_110;
  try {
    value_110 = +req_34.params.id;
    let value_111 = await getSupportScriptById(value_110);
    if (!value_111) {
      res_34.status(404).send({
        error: "Not found support script with id: " + value_110
      });
    } else {
      value_111 = filterScripts(value_111, req_34.locals.fl);
      res_34.send(value_111);
    }
  } catch (error_25) {
    res_34.status(500).send({
      error: "Error getting support script with id: " + value_110
    });
  }
});
const getSupportScripts = () => {
  return new Promise((resolve_6, reject_6) => {
    const value_112 = supportScriptsCache.get("sscKey");
    if (value_112) {
      return resolve_6(value_112);
    }
    fs.readFile(config.get("supportScriptsPath"), (arg1_111, arg2_26) => {
      if (arg1_111) {
        return reject_6(arg1_111);
      }
      try {
        const value_113 = JSON.parse(arg2_26);
        if (!value_113 || !Array.isArray(value_113) || value_113.length === 0) {
          return reject_6(new Error("There is no scripts in JSON manifest"));
        }
        let value_114 = 1;
        for (s of value_113) {
          if (s.regex) {
            s.regex = new RegExp(s.regex);
          }
          s.id = value_114++;
        }
        supportScriptsCache.set("sscKey", value_113, 60);
        return resolve_6(value_113);
      } catch (error_26) {
        return reject_6(new Error("Can not parse support scripts"));
      }
    });
  });
};
const filterScripts = (arg1_112, arg2_27) => {
  if (!arg2_27 || arg2_27.length === 0) {
    arg2_27 = config.get("supportScriptFieldsToDisplay");
  }
  return rh.filterItems(arg1_112, arg2_27);
};
const getSupportScriptById = async arg1_113 => {
  const value_115 = await getSupportScripts();
  if (arg1_113 < 1 || arg1_113 > value_115.length) {
    return undefined;
  }
  return value_115[arg1_113 - 1];
};
router.get("/support_scripts/:id([0-9]+)/html", rh.requireAuth("/director-readonly"), async function (req_35, res_35) {
  try {
    if (_.endsWith(req_35.path, "/html")) {
      const value_116 = +req_35.params.id;
      let value_117 = await getSupportScriptById(value_116);
      if (!value_117) {
        return res_35.status(404).send({
          error: "Script not found"
        });
      }
      res_35.locals.query = req_35.query;
      return res_35.render("supportScriptsSub", {
        scriptId: value_116,
        scriptName: value_117.name,
        description: value_117.description,
        open: "<*",
        close: "*>"
      });
    } else {
      return res_35.status(400).send({
        error: "Must ends with \"/html\""
      });
    }
  } catch (error_27) {
    res_35.status(500).send({
      error: "Error getting support script"
    });
  }
});
router.post("/support_scripts/:id([0-9]+)", rh.requireAuth("/director-readonly"), rh.parseQ, function (req_36, res_36) {
  handleSupportScriptExecution(req_36, res_36);
});
const handleSupportScriptExecution = async (req_37, arg2_28) => {
  try {
    const value_118 = +req_37.params.id;
    const SubscriptionClient_2 = req_37.body.SubscriptionClient;
    if (!req_37.body.command) {
      return arg2_28.status(400).send({
        error: "Command is not valid"
      });
    }
    let value_119 = req_37.body.command.trim();
    const value_120 = await getSupportScriptById(value_118);
    const value_121 = isValidScript(value_120, value_119);
    if (value_121 !== null) {
      return arg2_28.status(400).send(value_121);
    }
    value_119 = value_120.prefix + " " + value_120.path + "/" + value_119;
    if (SubscriptionClient_2) {
      subscribeExecuteSupportScript(req_37, arg2_28, value_119, SubscriptionClient_2);
    } else {
      executeSupportScript(req_37, arg2_28, value_119);
    }
  } catch (error_28) {
    arg2_28.status(500).send({
      error: "Error executing script"
    });
  }
};
const isValidScript = (arg1_114, arg2_29) => {
  if (!arg1_114) {
    return {
      error: "Not found support script"
    };
  }
  if (!arg1_114.regex || typeof arg1_114.regex.exec !== "function") {
    return {
      error: "Missing regex or regex is not properly defined"
    };
  }
  const value_122 = arg1_114.regex.exec(arg2_29);
  if (!arg2_29 || !value_122 || arg2_29 !== value_122[0]) {
    return {
      error: "Command is not valid"
    };
  }
  if (!arg1_114.path) {
    return {
      error: "Ivalid script path"
    };
  }
  const value_123 = config.get("supportScriptAllowablePrefixes");
  if (!arg1_114.prefix || !Array.isArray(value_123) || !value_123.includes(arg1_114.prefix)) {
    return {
      error: "Invalid script prefix"
    };
  }
  return null;
};
const subscribeExecuteSupportScript = (req_38, res_37, arg3_3, arg4) => {
  const subscription = ev.addSubscription({
    route: req_38.baseUrl + req_38.path,
    url: req_38.originalUrl
  });
  const subscriptionId_5 = subscription.initSubscription(req_38);
  const value_124 = {};
  let items_13 = [];
  const value_125 = _.throttle(() => {
    if (items_13.length > 0) {
      const items_13_2 = items_13;
      items_13 = [];
      subscription.emitToClient(items_13_2);
    }
  }, 100, {
    leading: true,
    trailing: true
  });
  subscription.on("end", () => {
    if (value_124) {
      killSpawn(value_124.command);
    }
  });
  subscription.on("start", () => {
    value_124.callback = arg1_115 => {
      items_13.push(arg1_115.toString("utf8"));
      value_125();
    };
    value_124.command = child_process.spawn(arg3_3, [], {
      shell: true,
      detatched: true
    });
    value_124.command.stdout.on("data", value_124.callback);
    value_124.command.stderr.on("data", arg1_116 => {
      logger.error("sysman stderr: " + arg1_116);
      value_124.callback(arg1_116);
    });
    value_124.command.on("exit", (arg1_117, arg2_30) => {
      if (arg1_117 === 0) {
        value_124.callback("Script execution completed successfully");
      } else {
        if (arg2_30) {
          value_124.callback("Script terminated by signal: " + arg2_30);
        } else {
          value_124.callback("Script execution failed with code " + arg1_117);
        }
      }
    });
  });
  subscription.init(arg4);
  res_37.send({
    subscriptionId: subscriptionId_5
  });
};
const executeSupportScript = (arg1_118, arg2_31, arg3_4) => {
  const value_126 = child_process.spawn(arg3_4, [], {
    shell: true
  });
  value_126.stdout.on("data", arg1_119 => {
    arg2_31.write(arg1_119);
  });
  value_126.stderr.on("data", arg1_120 => {
    logger.error("sysman stderr: " + arg1_120);
    arg2_31.write(arg1_120);
  });
  value_126.on("close", arg1_121 => {
    arg2_31.end();
  });
  arg1_118.once("abort", () => {
    killSpawn(value_126);
  });
  arg1_118.once("close", arg1_122 => {
    killSpawn(value_126);
  });
  arg2_31.header({
    "content-type": "text/plain"
  });
};
