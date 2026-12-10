// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var net = require("net");
const {performance} = require("perf_hooks");
var _ = require("lodash");
var expat = require("node-expat");
var loki = require("lokijs");
var crypto = require("crypto");
var async = require("async");
var util = require("util");
var router = require("express").Router();
var events = require("events");
var assert = require("assert");
var fs = require("fs");
var sift = require("sift");
var rh = require("./routeHelper.js");
var queueAndThrottle = require("./queueAndThrottle.js");
var stats = require("./stats");
var c4SoapQueueFactory = require("./soapQueue.js");
var c4soapqueue;
var c4SoapEventsFactory = require("./soapEventConnection.js");
var c4soapevents;
var Promise = require("bluebird");
var bindingManager = null;
var networkBindingManager = null;
exports = module.exports = new events.EventEmitter();
exports.directorUuid = null;
exports.directorName = "Controller";
exports.directorId = 0;
exports.directorItem = null;
var config = require("./config");
var logger = require("./logger");
var ev = require("./eventSubscriptions");
exports.parsedProject = {};
exports.DeviceZServersTable = [];
exports.temp = require("temp");
exports.temp.track();
exports.isInitialized = false;
exports.VariablesTable = [];
exports.VariablesTableIndexed = {};
exports.ItemHasVariables = {};
exports.ProjectProperties = {};
exports.LocaleInfo = [];
var emitEvent;
exports.emitEvent = emitEvent = function (arg1, arg2) {
  setImmediate(function () {
    exports.emit(arg1, arg2);
  });
};
exports.init = function () {
  bindingManager = require("./bindingManager.js");
  router.use("", bindingManager.init());
  networkBindingManager = require("./networkBindingManager.js");
  router.use("", networkBindingManager.init());
  networkBindingManager.on("bNetworkConnectionsChanged", function (arg1_2) {
    exports.emit("bNetworkConnectionsChanged", arg1_2);
  });
  networkBindingManager.on("bNetworkBindingsChanged", function (arg1_3) {
    exports.emit("bNetworkBindingsChanged", arg1_3);
  });
  c4soapqueue = c4SoapQueueFactory.Queue(config.get("ip"), config.get("port"));
  exports.router = router;
  router.use(waitForConnected);
  exports.isInitialized = true;
  emitEvent("initialized");
};
function waitForConnected(arg1_4, arg2_2, arg3) {
  if (exports.DirectorStatus !== "connected" && exports.DirectorStatus !== "locked") {
    var value_2 = rh.onWithTimeout(exports, "bDirectorStatus", function (arg1_5) {
      if (exports.DirectorStatus === "connected") {
        value_2({
          clear: true,
          removeListener: true
        });
        arg3();
      }
    }, function (arg1_6) {
      value_2({
        clear: true,
        removeListener: true
      });
      arg2_2.status(400).send(new Error("Timeout waiting to connect to director"));
    }, 120000);
  } else {
    arg3();
  }
}
function stringToBoolean(input) {
  switch (input.toString().toLowerCase()) {
    case "false":
    case "no":
    case "0":
    case "":
      return false;
    default:
      return true;
  }
}
var logFullResponses = config.get("logFullResponses");
var c4soap;
exports.c4soap = c4soap = function (arg1_7, arg2_3, arg3_2) {
  let value_3 = crypto.randomBytes(16).toString("hex");
  arg1_7 = arg1_7.replace("<c4soap", "<c4soap seq=\"" + value_3 + "\"");
  logger.info("Sending c4soap request:", arg3_2 ? arg1_7.replace(arg3_2, "*********") : arg1_7);
  c4soapqueue.request({
    command: arg1_7,
    callback: function () {
      if (_.isFunction(arg2_3)) {
        let value_4 = arguments[1];
        if (value_4 && typeof value_4 == "string") {
          if (logFullResponses) logger.info("Received c4soap response", value_4); else logger.info("Received c4soap response", value_4.substr(0, 160));
        }
        arg2_3.apply(null, arguments);
      }
      if (exports.DirectorStatus === "connected") emitEvent("SystemEvent", {
        evtName: "OnAlive"
      });
    }
  });
};
router.get("/api/v1/version", function (req, res) {
  c4soapAsync("<c4soap name=\"GetVersionInfo\" async=\"false\"/>").then(function (arg1_8) {
    var value_5 = rh.parseXML(arg1_8);
    if (value_5 && value_5.c4soap && value_5.c4soap.versions && value_5.c4soap.versions.version) res.send(value_5.c4soap.versions.version); else res.status(400).send({
      error: value_5
    });
  }).catch(function (error_2) {
    logger.error("Error with response from GetVersionInfo: " + error_2.message);
    res.status(500).send({
      error: error_2.message
    });
  });
});
router.get("/api/v1/project_version", function (req_2, res_2) {
  var value_6 = null;
  var SUBSCRIPTIONCLIENT_2 = req_2.query.SUBSCRIPTIONCLIENT;
  if (SUBSCRIPTIONCLIENT_2) {
    value_6 = ev.addSubscription({
      route: req_2.baseUrl + req_2.path,
      url: req_2.originalUrl
    });
    var subscriptionId_2 = value_6.initSubscription(req_2);
    value_6.addEvent("bProjectVersionChanged");
    value_6.on("bProjectVersionChanged", function (arg1_9) {
      value_6.emitToClient({
        project_version: arg1_9
      });
    });
    value_6.on("end", function () {});
    value_6.on("start", function () {
      value_6.emitToClient({
        project_version: exports.ProjectVersion
      });
    });
    value_6.init(SUBSCRIPTIONCLIENT_2);
    res_2.send({
      subscriptionId: subscriptionId_2
    });
  } else {
    res_2.send({
      project_version: exports.ProjectVersion
    });
  }
});
router.get("/api/v1/project_version/html", rh.genericSubscription);
router.get("/api/v1/director_info", function (req_3, res_3) {
  var value_7 = {};
  value_7.driver = config.get("primaryControllerDriver");
  value_7.directorDeviceId = exports.directorId;
  value_7.directorIP = config.get("currentDirectorIP");
  value_7.directorMAC = config.get("systemMacAddress");
  value_7.directorUUID = exports.directorUuid;
  value_7.directorName = exports.directorName;
  value_7.directorCommonName = config.get("systemCommonName");
  getVersionInfo().then(function (versionsArg) {
    value_7.versions = versionsArg;
    res_3.send(value_7);
  }).catch(function (error_3) {
    logger.error("Error getting version info", error_3);
    res_3.status(500).send({
      error: error_3.message,
      detail: JSON.stringify(error_3)
    });
  });
});
router.get("/api/v1/xml", rh.requireAuth("/director-readonly"), function (req_4, res_4) {
  var DETAIL_2 = req_4.query.DETAIL;
  if (!DETAIL_2) DETAIL_2 = "0";
  c4soap("<c4soap name=\"GetItems\" async=\"False\"><param name=\"filter\" type=\"number\">" + DETAIL_2 + "</param></c4soap>", function (arg1_10, arg2_4) {
    res_4.header({
      "content-type": "text/xml"
    });
    res_4.send(arg2_4);
  });
});
router.put("/api/v1/commands", rh.requireAuth("/director-readonly"), function (req_5, res_5) {
  var command_2 = req_5.body.command;
  if (!command_2) {
    res_5.status(400).send({
      error: "No command specified"
    });
    return;
  }
  var tParams_2 = req_5.body.tParams;
  if (!tParams_2) tParams_2 = req_5.body.params;
  if (!tParams_2) tParams_2 = {};
  var optionalQueryParam = rh.getOptionalQueryParam(req_5.body.async, false);
  sendCommand(command_2, tParams_2, optionalQueryParam, function (arg1_11, arg2_5) {
    if (arg1_11) {
      res_5.status(500).send({
        error: arg1_11.message
      });
      return;
    }
    res_5.send({
      status: arg2_5
    });
  });
});
var authenticate;
exports.authenticate = authenticate = function (usernameArg, passwordArg, arg3_3) {
  exports.username = usernameArg;
  exports.password = passwordArg;
  c4soapqueue.init({
    username: usernameArg,
    password: passwordArg,
    callback: function (arg1_12) {
      if (arg1_12 && arg1_12.status == "success") {
        logger.info("Soap queue initialized: ", arg1_12.status);
        emitEvent("bDirectorAuthenticated", true);
      } else if (arg1_12) {
        logger.warn("Authentication failure: ", arg1_12.status);
      } else {
        logger.error("Soap Queue error");
      }
      arg3_3(arg1_12);
    }
  });
};
function coerce(input_2) {
  var number = Number(input_2);
  if (!isNaN(number) && number + 1 != number) {
    return number;
  }
  var value_8 = input_2.toLowerCase();
  if (value_8 == "true") {
    return true;
  }
  if (value_8 == "false") {
    return false;
  }
  return input_2;
}
function ManualDecodeZigbee(arg1_13) {
  arg1_13 = arg1_13.decodeHTML();
  var Parser_2 = new expat.Parser("UTF-8");
  var value_9 = null;
  var value_10 = {};
  var items = [];
  var items_2 = [];
  var value_11 = null;
  Parser_2.on("startElement", function (value_9Arg, arg2_6) {
    if (items_2.length > 2) {
      var value_12 = items_2[items_2.length - 1];
      var value_13 = items_2[items_2.length - 2];
      var value_14 = items_2[items_2.length - 3];
      if (value_13 == "znodes" && value_12 == "item" && value_9Arg == "fw_ver_") {
        value_9 = value_9Arg;
      } else if (value_13 == "znodes" && value_12 == "item" && value_9Arg == "online_") {
        value_9 = value_9Arg;
      } else if (value_13 == "znodes" && value_12 == "item" && value_9Arg == "updating_") {
        value_9 = value_9Arg;
      } else if (value_13 == "znodes" && value_12 == "item" && value_9Arg == "update_percentage_") {
        value_9 = value_9Arg;
      } else if (value_13 == "znodes" && value_12 == "item" && value_9Arg == "has_rssi_") {
        value_9 = value_9Arg;
      } else if (value_13 == "znodes" && value_12 == "item" && value_9Arg == "rssi_") {
        value_9 = value_9Arg;
      } else if (value_13 == "znodes" && value_12 == "item" && value_9Arg == "signal_strength_") {
        value_9 = value_9Arg;
      } else if (value_13 == "znodes" && value_12 == "item" && value_9Arg == "awake_") {
        value_9 = value_9Arg;
      } else if (value_13 == "znodes" && value_12 == "item" && value_9Arg == "has_battery_level_") {
        value_9 = value_9Arg;
      } else if (value_13 == "znodes" && value_12 == "item" && value_9Arg == "battery_level_") {
        value_9 = value_9Arg;
      } else if (value_13 == "znodes" && value_12 == "item" && value_9Arg == "last_contact_") {
        value_9 = value_9Arg;
      } else if (value_13 == "znodes" && value_12 == "item" && value_9Arg == "boot_count_") {
        value_9 = value_9Arg;
      } else if (value_13 == "znodes" && value_12 == "item" && value_9Arg == "reboots_") {
        value_9 = value_9Arg;
      } else if (value_13 == "znodes" && value_12 == "item" && value_9Arg == "source_route_failures_") {
        value_9 = value_9Arg;
      } else if (value_13 == "znodes" && value_12 == "item" && value_9Arg == "many_to_one_route_failures_") {
        value_9 = value_9Arg;
      } else if (value_14 == "znodes" && value_13 == "item" && value_12 == "lid_" && value_9Arg == "id_") {
        value_9 = value_9Arg;
      } else {
        value_9 = null;
      }
    } else {
      if (items_2[0] == "c4soap" && value_9Arg == "param" && arg2_6.name == "id") {
        value_9 = "param_id";
      }
    }
    items_2.push(value_9Arg);
  });
  Parser_2.on("text", function (arg1_14) {
    if (value_9 == "param_id") {
      value_11 = coerce(arg1_14.trim());
    } else if (value_9 != null) {
      if (value_9 == "id_") value_10[value_9] = rh.getZigbeeAddress(arg1_14.trim()); else value_10[value_9] = coerce(arg1_14.trim());
    }
    value_9 = null;
  });
  Parser_2.on("endElement", function (arg1_15) {
    if (items_2.length > 2) {
      var value_15 = items_2[items_2.length - 1];
      var value_16 = items_2[items_2.length - 2];
      if (value_15 == "item" && value_16 == "znodes") {
        items.push(value_10);
        value_10 = {};
      }
    }
    items_2.pop();
  });
  if (!Parser_2.parse(arg1_13)) {
    logger.error("parse error", Parser_2.getError());
  }
  return {
    evtName: "OnZigbeeNodesChanged",
    id: value_11,
    znodes: {
      name: "znodes",
      type: "string",
      znodes: items
    }
  };
}
var c4soapIdDevice = new RegExp(/^<c4soap[\s\S]+?"iddevice".+?>(.+?)</m);
var OnDataToUIListeners = {};
exports.onDataToUIWithTimeout = function (arg1_16, arg2_7, arg3_4, arg4) {
  if (!OnDataToUIListeners[arg1_16]) OnDataToUIListeners[arg1_16] = 0;
  OnDataToUIListeners[arg1_16]++;
  var callback_2 = function (arg1_17) {
    if (arg1_17.iddevice == arg1_16) {
      arg2_7.apply(null, arguments);
    }
  };
  var callback_3 = function () {
    OnDataToUIListeners[arg1_16]--;
    arg3_4.apply(null, arguments);
  };
  var value_17 = rh.onWithTimeout(exports, "OnDataToUI", callback_2, callback_3, arg4);
  var callback_4 = function (arg1_18) {
    if (arg1_18 && (arg1_18.clear || arg1_18.removeListener)) {
      OnDataToUIListeners[arg1_16]--;
      if (OnDataToUIListeners[arg1_16] == 0) delete OnDataToUIListeners[arg1_16];
    }
    value_17.apply(null, arguments);
  };
  return callback_4;
};
var ondatatouiIndex = 0;
exports.setMaxListeners(300);
var OnDataToUIListenersCallbacks = {};
exports.onDataToUI = function (arg1_19, arg2_8) {
  if (!Array.isArray(arg1_19)) arg1_19 = [arg1_19];
  var callback_5 = function (arg1_20) {
    if (!OnDataToUIListeners[arg1_20]) {
      OnDataToUIListeners[arg1_20] = 0;
      OnDataToUIListenersCallbacks[arg1_20] = {};
    }
    OnDataToUIListeners[arg1_20]++;
    if (typeof arg2_8.prototype.ondatatouiIndex == "undefined") arg2_8.prototype.ondatatouiIndex = ondatatouiIndex++;
    var callback_6 = function (arg1_21) {
      if (arg1_21.iddevice == arg1_20 || arg1_20 == "any") arg2_8.apply(null, arguments);
    };
    OnDataToUIListenersCallbacks[arg1_20][arg2_8.prototype.ondatatouiIndex] = callback_6;
    exports.on("OnDataToUI", callback_6);
  };
  for (var value_18 = 0; value_18 < arg1_19.length; value_18++) {
    var value_19 = arg1_19[value_18];
    callback_5(value_19);
  }
};
exports.removeOnDataToUIListener = function (arg1_22, arg2_9) {
  if (!Array.isArray(arg1_22)) arg1_22 = [arg1_22];
  for (var value_20 = 0; value_20 < arg1_22.length; value_20++) {
    var value_21 = arg1_22[value_20];
    if (typeof OnDataToUIListenersCallbacks[value_21] == "object") {
      var value_22 = OnDataToUIListenersCallbacks[value_21][arg2_9.prototype.ondatatouiIndex];
      if (value_22) {
        OnDataToUIListeners[value_21] -= 1;
        delete OnDataToUIListenersCallbacks[value_21][arg2_9.prototype.ondatatouiIndex];
        exports.removeListener("OnDataToUI", value_22);
      }
      if (OnDataToUIListeners[value_21] == 0) {
        delete OnDataToUIListeners[value_21];
        delete OnDataToUIListenersCallbacks[value_21];
      }
    }
  }
};
var OnDataToUIRawListeners = {};
var ondatatouirawIndex = 0;
exports.onDataToUIRawWithTimeout = function (arg1_23, arg2_10, arg3_5, arg4_2) {
  if (!OnDataToUIRawListeners[arg1_23]) OnDataToUIRawListeners[arg1_23] = 0;
  OnDataToUIRawListeners[arg1_23]++;
  var callback_7 = function (arg1_24) {
    if (arg1_24.iddevice == arg1_23) {
      arg2_10.apply(null, arguments);
    }
  };
  var callback_8 = function () {
    OnDataToUIRawListeners[arg1_23]--;
    arg3_5.apply(null, arguments);
  };
  var value_23 = rh.onWithTimeout(exports, "OnDataToUIRaw", callback_7, callback_8, arg4_2);
  var callback_9 = function (arg1_25) {
    if (arg1_25 && (arg1_25.clear || arg1_25.removeListener)) {
      OnDataToUIRawListeners[arg1_23]--;
      if (OnDataToUIRawListeners[arg1_23] == 0) delete OnDataToUIRawListeners[arg1_23];
    }
    value_23.apply(null, arguments);
  };
  return callback_9;
};
var OnDataToUIRawListenersCallbacks = {};
exports.onDataToUIRaw = function (arg1_26, arg2_11) {
  if (!Array.isArray(arg1_26)) arg1_26 = [arg1_26];
  for (var value_24 = 0; value_24 < arg1_26.length; value_24++) {
    var value_25 = arg1_26[value_24];
    (function (arg1_27) {
      if (!OnDataToUIRawListeners[arg1_27]) {
        OnDataToUIRawListeners[arg1_27] = 0;
        OnDataToUIRawListenersCallbacks[arg1_27] = {};
      }
      OnDataToUIRawListeners[arg1_27]++;
      if (typeof arg2_11.prototype.ondatatouirawIndex == "undefined") arg2_11.prototype.ondatatouirawIndex = ondatatouirawIndex++;
      var callback_10 = function (arg1_28) {
        if (arg1_28.iddevice == arg1_27 || arg1_27 == "any") arg2_11.apply(null, arguments);
      };
      OnDataToUIRawListenersCallbacks[arg1_27][arg2_11.prototype.ondatatouirawIndex] = callback_10;
      exports.on("OnDataToUIRaw", callback_10);
    })(value_25);
  }
};
exports.removeOnDataToUIRawListener = function (arg1_29, arg2_12) {
  if (!Array.isArray(arg1_29)) arg1_29 = [arg1_29];
  for (var value_26 = 0; value_26 < arg1_29.length; value_26++) {
    var value_27 = arg1_29[value_26];
    if (typeof OnDataToUIRawListenersCallbacks[value_27] == "object") {
      var value_28 = OnDataToUIRawListenersCallbacks[value_27][arg2_12.prototype.ondatatouirawIndex];
      if (value_28) {
        OnDataToUIRawListeners[value_27] -= 1;
        exports.removeListener("OnDataToUIRaw", value_28);
      }
      if (OnDataToUIRawListeners[value_27] == 0) {
        delete OnDataToUIRawListeners[value_27];
        delete OnDataToUIRawListenersCallbacks[value_27];
      }
    }
  }
};
exports.parseEventToJSON = function (arg1_30, arg2_13) {
  var value_29 = {};
  if (typeof arg2_13 == "undefined") arg2_13 = true;
  value_29 = rh.parser.toJson(arg1_30, {
    sanitize: false,
    object: true,
    coerce: arg2_13
  });
  var param_2 = value_29.c4soap.param;
  if (typeof param_2 === "undefined") param_2 = [];
  if (typeof param_2.length === "undefined") param_2 = [param_2];
  var value_30 = {};
  value_30.evtName = value_29.c4soap.name;
  for (var value_31 = 0; value_31 < param_2.length; value_31++) {
    var value_32 = param_2[value_31];
    if (value_32.type.toLowerCase() == "string") {
      if (typeof value_32.$t != "undefined" && value_32.$t != null) {
        value_30[value_32.name] = value_32.$t;
      } else {
        value_30[value_32.name] = value_32;
      }
    } else if (value_32.type.toLowerCase() == "ulong") {
      value_30[value_32.name] = Number(value_32.$t);
      if (value_30[value_32.name] + 1 == value_30[value_32.name]) value_30[value_32.name] = value_32.$t;
    } else if (value_32.type.toLowerCase() == "int") {
      value_30[value_32.name] = Number(value_32.$t);
    } else if (value_32.type.toLowerCase() == "xml") {
      var value_33 = _.omit(value_32, ["name", "type"]);
      value_30[value_32.name] = value_33;
    } else {
      value_30[value_32.name] = value_32.$t;
    }
  }
  return value_30;
};
var eventQueue = async.queue(function (arg1_31, arg2_14) {
  let {evt, evtName} = arg1_31;
  processEvent(evt, evtName);
  arg2_14();
}, 1);
var eventQueuePauseTID;
function processEvent(arg1_32, arg2_15) {
  var value_34;
  if (exports.DirectorStatus == "noclients") return;
  if (arg2_15 == "OnAlive") {
    if (arg1_32.indexOf("Getting Item") != -1) {
      return;
    }
  }
  if (arg2_15 == "OnItemAdded") {
    eventQueue.pause();
    performance.mark("itemadded-begin");
    eventQueuePauseTID = setTimeout(function () {
      logger.error("Unable to add item.  Time out.  Exiting.");
      process.exit();
    }, 240000);
  }
  try {
    if (arg2_15 == "OnZigbeeNodesChanged") {
      if (exports.listeners("bZigbeeNodesChanged").length == 1 && exports.listeners("bZigbeeGotAllNodes").length == 1) {
        logger.info("Ignoring zigbee nodes update because nobody is listening.");
        return;
      }
      value_34 = ManualDecodeZigbee(arg1_32);
      if (value_34 == null) {
        return;
      }
    } else if (arg2_15 == "OnDataToUI") {
      var value_35 = c4soapIdDevice.exec(arg1_32)[1];
      if (ev.anybodyListening("OnDataToUIRaw", value_35)) {
        ev.processOnDataToUiRaw(arg1_32, value_35);
      }
      if (OnDataToUIRawListeners[value_35] > 0 || OnDataToUIRawListeners.any > 0) {
        emitEvent("OnDataToUIRaw", {
          evtName: "OnDataToUIRaw",
          iddevice: value_35,
          xml: arg1_32
        });
      }
      if (ev.anybodyListening("OnDataToUI", value_35) || OnDataToUIListeners[value_35] > 0 || OnDataToUIListeners.any > 0) {
        value_34 = exports.parseEventToJSON(arg1_32);
        ev.processOnDataToUi(value_34, value_35);
      } else {
        return;
      }
    } else {
      value_34 = exports.parseEventToJSON(arg1_32);
    }
    arg1_32 = null;
    if (value_34.evtName == "OnVariableChanged") {
      var value_36 = value_34.iddevice + ":" + value_34.idvariable;
      if (exports.VariablesTable) {
        var value_37 = exports.VariablesTableIndexed[value_36];
        if (value_37) {
          parseVariableValue(value_34);
          value_37.value = value_34.value;
          value_37.varIndex = value_36;
          var value_38 = Object.assign({}, value_37);
          emitEvent("bVariableChanged", value_38);
        }
      }
    }
    if (value_34.evtName == "OnVariableRenamed") {
      exports.onItemVariableChanged(value_34);
    }
    if (value_34.evtName == "OnVariableRemoved") {
      exports.onItemVariableChanged(value_34);
    }
    if (value_34.evtName == "OnVariableAdded") {
      exports.onItemVariableChanged(value_34);
    }
    if (value_34.evtName == "OnUserVariableAdded") {
      exports.onItemVariableChanged(value_34);
    }
    if (value_34) {
      emitEvent(value_34.evtName, value_34);
      emitEvent("SystemEvent", value_34);
      ev.processOnSystemEvent(value_34);
    }
  } catch (error_4) {
    logger.warn("Exception processing event: ", error_4.stack, arg1_32);
  }
}
exports.reset = function () {
  exports.VariablesTable = [];
  exports.VariablesTableIndexed = {};
  exports.ProjectProperties = {};
  exports.parsedProject = {};
  exports.DeviceZServersTable = [];
  exports.ProjectName = "";
  exports.DirectorStatus = "initializing";
  exports.ProjectVersion = -1;
  versionInfo = null;
  DirectorLocales = [];
  removedDevices = {};
  itemChangedQueueReinserted = {};
  itemChangedQueue.tasks = [];
  networkBindingManager.reset();
  exports.Items.reset(exports);
  if (projectParseQueue && projectParseQueue.emptyQueue) projectParseQueue.emptyQueue();
  projectParsed = false;
  exports.removeAllListeners("ProjectParseError");
};
exports.disconnect = function () {
  exports.reset();
  exports.LocaleInfo = [];
  exports.Timezone = "";
  exports.removeAllListeners();
  clearTimeout(EventLoopReconnectTID);
  if (EventLoopClient) {
    clearEventLoop();
  }
};
function clearEventLoop() {
  if (EventLoopClient) {
    EventLoopClient.end();
    EventLoopClient.destroy();
    EventLoopClient = null;
  }
}
var EventLoopClient = null;
var EventLoopReconnectTID = null;
exports.DirectorStatus = "initializing";
var changeDirectorStatus;
exports.changeDirectorStatus = changeDirectorStatus = function (DirectorStatusArg, arg2_16) {
  if (DirectorStatusArg != exports.DirectorStatus || arg2_16) {
    if (typeof exports.gIsLocked != "undefined" && exports.gIsLocked) DirectorStatusArg = "locked";
    if (arg2_16 && DirectorStatusArg == "Idle") DirectorStatusArg = "connected";
    if (DirectorStatusArg != exports.DirectorStatus) logger.warn("Director status:", DirectorStatusArg);
    exports.DirectorStatus = DirectorStatusArg;
    emitEvent("bDirectorStatus", DirectorStatusArg);
  }
};
var projectVersionUpdateInProgress = null;
function updateProjectVersion(ProjectVersionArg) {
  if (ProjectVersionArg != exports.ProjectVersion) {
    exports.ProjectVersion = ProjectVersionArg;
    if (projectVersionUpdateInProgress) projectVersionUpdateInProgress({
      clear: true,
      removeListener: true
    });
    projectVersionUpdateInProgress = rh.onWithTimeout(exports, "bProjectParsedByBroker", function (arg1_33) {
      emitEvent("bProjectVersionChanged", ProjectVersionArg);
      projectVersionUpdateInProgress({
        clear: true,
        removeListener: true
      });
      projectVersionUpdateInProgress = null;
    }, function (arg1_34) {
      logger.error("Project version changed, but we timed out waiting to parse the project");
      projectVersionUpdateInProgress({
        clear: true,
        removeListener: true
      });
      projectVersionUpdateInProgress = null;
    }, 5 * 60 * 1000);
  }
}
var projParseTID = null;
function tryParseProject(arg1_35) {
  exports.reset();
  if (projParseTID != null) clearTimeout(projParseTID);
  exports.getProject(function (arg1_36) {
    if (!arg1_36) logger.info("Project Parsed successfully.");
    if (arg1_35) arg1_35(arg1_36);
  });
}
var disableEvents;
exports.disableEvents = disableEvents = function () {
  logger.info("Disable events...");
  if (c4soapevents && c4soapevents.destroy) {
    c4soapevents.destroy();
  }
};
var projectParsed = false;
var enableEvents;
exports.enableEvents = enableEvents = function (arg1_37) {
  logger.info("Enable Events...");
  if (c4soapevents && c4soapevents.destroy) {
    c4soapevents.destroy();
  }
  c4soapevents = c4SoapEventsFactory.Events(config.get("ip"), config.get("port"));
  c4soapevents.init({
    username: exports.username,
    password: exports.password,
    callback: function (arg1_38, arg2_17, arg3_6) {
      if (arg1_38) {
        logger.warn("Error in soap event stream: ", arg1_38);
        return;
      }
      if (arg1_37.web == "disconnected") {
        return;
      }
      if (projectParsed || arg3_6.indexOf("OnVar") == 0 || arg3_6.indexOf("OnProject") == 0) {
        eventQueue.push({
          evt: arg2_17,
          evtName: arg3_6
        });
      }
    }
  });
  c4soapevents.on("disconnect", function () {
    logger.info("director disconnected from c4soap event stream.");
    changeDirectorStatus("disconnected");
    logger.info("flushing project parse queue.");
    projectParseQueue.emptyQueue();
    projectParsed = false;
  });
  c4soapevents.on("enabled", function () {
    logger.info("events stream authenticated; emitting bEventsEnabled");
    emitEvent("bEventsEnabled", true);
  });
};
exports.initialParseProject = function () {
  performance.mark("parseproject-begin");
  return new Promise(function (resolve_2, reject_2) {
    tryParseProject(function (arg1_39) {
      if (!arg1_39) {
        performance.mark("parseproject-end");
        performance.measure("parseproject", "parseproject-begin", "parseproject-end");
        projectParsed = true;
        logger.info("initialParseProject; project parsed.  Getting timezone and updating network info.");
        exports.checkIsLocked().then(function () {
          exports.getTimezoneAndLocale(function () {
            resolve_2();
          });
        });
      } else {
        reject_2(arg1_39);
      }
    });
  });
};
exports.on("OnControllerDisabled", function (arg1_40) {
  updateDisabledControllers().then(function () {
    emitEvent("bProjectParsedByBroker", {});
  });
});
exports.on("OnProjectClear", function (arg1_41) {
  logger.info("Resetting broker state on project clear");
  exports.reset();
  exports.DirectorStatus = "initializing";
});
exports.on("OnLocaleChanged", function (arg1_42) {
  logger.info("Getting updated locale info");
  getTimezoneAndLocale(() => {
    emitEvent("bLocaleChanged", {});
  });
});
exports.reloadAllProjectVariables = function () {
  if (exports.DirectorStatus != "initializing") {
    return exports.getAllProjectVariables();
  } else {
    logger.warn("Project reinitializing again - skipping getting variables this time.");
  }
};
function parseAndReload(arg1_43) {
  exports.reset();
  getProject(function () {
    exports.reloadAllProjectVariables().then(function () {
      return bindingManager.initializeBindings();
    }).then(function () {
      return networkBindingManager.initializeNetworkBindings();
    }).then(function () {
      emitEvent(arg1_43);
    });
  });
}
exports.on("OnProjectNew", function (arg1_44) {
  var value_39 = rh.onWithTimeout(exports, "OnAlive", function (arg1_45) {
    if (arg1_45.status == "Download is loading a project") {
      value_39({
        clear: true,
        removeListener: true
      });
      logger.info("Project New but director is loading a new project.  Waiting for OnProjectLoaded");
    }
  }, function (arg1_46) {
    if (arg1_46 == "timeout") {
      logger.info("Resetting broker state on project new");
      parseAndReload("bProjectNew");
    }
  }, 2000);
});
exports.on("OnProjectLoaded", function (arg1_47) {
  logger.info("Resetting broker state on project loaded");
  parseAndReload("bProjectLoaded");
});
exports.on("OnProjectLocked", function (arg1_48) {
  logger.info("Project Locked - Possibly updating.");
  exports.gIsLocked = true;
  changeDirectorStatus("locked");
});
exports.on("OnProjectEnterLock", function (arg1_49) {
  logger.info("Project Enter Lock - Possibly updating.");
  exports.gIsLocked = true;
  changeDirectorStatus("locked");
});
exports.on("OnProjectLeaveLock", function (arg1_50) {
  logger.info("Project unlocked.");
  exports.gIsLocked = false;
  changeDirectorStatus("connected");
});
exports.on("OnProjectPropertyChanged", function (arg1_51) {
  if (arg1_51.name == "project_version") {
    var number_2 = parseInt(arg1_51.newvalue);
    if (number_2 != exports.ProjectVersion && !projectVersionUpdateInProgress) {
      exports.ProjectVersion = number_2;
      emitEvent("bProjectVersionChanged", number_2);
    }
  }
});
exports.on("bVariableChanged", function (arg1_52) {
  if (!exports.ItemTableIndexedByDevice[arg1_52.id]) return;
  if (exports.RoomList.indexOf(arg1_52.id) != -1) {
    if (arg1_52.variableId == 1029 || arg1_52.variableId == 1012) {
      if (arg1_52.variableId == 1029) {
        let value_40 = projectItems.find({
          id: arg1_52.id
        })[0];
        let roomHidden_2 = value_40.roomHidden;
        let value_41 = arg1_52.value ? true : false;
        if (roomHidden_2 != value_41) {
          value_40.roomHidden = value_41;
          exports.Items.update(value_40);
        }
      }
      if (arg1_52.variableId == 1012) {
        let value_42 = projectItems.find({
          id: arg1_52.id
        })[0];
        let tempHidden_2 = value_42.tempHidden;
        let value_43 = arg1_52.value ? false : true;
        if (tempHidden_2 != value_43) {
          value_42.tempHidden = value_43;
          exports.Items.update(value_42);
        }
      }
    }
  }
});
var updateTempRoomHiddenVariables;
exports.updateTempRoomHiddenVariables = updateTempRoomHiddenVariables = function () {
  if (Array.isArray(exports.RoomList)) {
    for (var value_44 = 0; value_44 < exports.RoomList.length; value_44++) {
      let value_46 = exports.RoomList[value_44] + ":" + 1029;
      if (typeof exports.VariablesTableIndexed[value_46] != "undefined") {
        exports.ItemTableIndexedByDevice[exports.RoomList[value_44]].roomHidden = exports.VariablesTableIndexed[value_46].value ? true : false;
      }
      value_46 = exports.RoomList[value_44] + ":" + 1012;
      if (typeof exports.VariablesTableIndexed[value_46] != "undefined") {
        var value_45 = true;
        if (exports.VariablesTableIndexed[value_46].value) value_45 = false;
        exports.ItemTableIndexedByDevice[exports.RoomList[value_44]].tempHidden = value_45;
      }
    }
  }
};
var versionInfo = null;
var getVersionInfo;
exports.getVersionInfo = getVersionInfo = function (arg1_53) {
  if (versionInfo) {
    if (arg1_53) arg1_53(versionInfo);
    return Promise.resolve(versionInfo);
  }
  var value_47 = "<c4soap name=\"GetVersionInfo\" async=\"False\"></c4soap>";
  return c4soapAsync(value_47).then(function (arg1_54) {
    if (arg1_54) {
      var value_48 = rh.parser.toJson(arg1_54, {
        object: true
      });
      value_48 = value_48.c4soap.versions.version;
      var value_49 = {};
      _.each(value_48, function (arg1_55) {
        value_49[arg1_55.name] = arg1_55;
      });
      versionInfo = value_49;
      if (arg1_53) {
        arg1_53(versionInfo);
      }
      return versionInfo;
    }
  });
};
var c4soapAsync = exports.c4soapAsync = function (arg1_56, arg2_18) {
  return new Promise(function (resolve_3, reject_3) {
    c4soap(arg1_56, function (arg1_57, arg2_19) {
      if (arg1_57) {
        reject_3(arg1_57);
        return;
      }
      resolve_3(arg2_19);
    }, arg2_18);
  });
};
var getAllVariablesFromDirector = function (arg1_58) {
  var value_50 = "<c4soap name=\"GetVariables\" async=\"False\"></c4soap>";
  return c4soapAsync(value_50).then(function (arg1_59) {
    var value_51 = rh.parser.toJson(arg1_59, {
      object: true
    });
    value_51 = value_51.c4soap.variables.variable;
    arg1_58(value_51);
  }).catch(function (error_5) {
    logger.warn("Exception processing getAllVariables: ", error_5.stack);
    throw error_5;
  });
};
var getVariableFromDirector = function (arg1_60, arg2_20) {
  return exports.sendCommandPromise("GetVariable", {
    iddevice: arg1_60,
    idvariable: arg2_20
  }, false).then(function (arg1_61) {
    let c4soap_2 = rh.parser.toJson(arg1_61, {
      sanitize: false,
      object: true,
      coerce: true
    }).c4soap;
    if (c4soap_2 && c4soap_2.variable) return c4soap_2.variable; else return Promise.reject(new Error("No such variable " + arg2_20 + " for device " + arg1_60));
  });
};
var parseVariableValue = function (arg1_62) {
  var $t_2 = arg1_62.$t;
  if (typeof $t_2 == "undefined") $t_2 = arg1_62.value;
  if (typeof $t_2 == "undefined") $t_2 = _.omit(arg1_62, ["evtName", "iddevice", "idvariable", "deviceid", "name", "readonly", "hidden", "bindingid", "bindingname", "type", "description", "snmpTrapEnabled", "$t"]);
  arg1_62.value = $t_2;
  delete arg1_62.$t;
};
function parseVariableObject(arg1_63) {
  var $t_3 = arg1_63.$t;
  if (typeof $t_3 == "undefined") $t_3 = arg1_63.value;
  if (typeof $t_3 == "undefined") {
    $t_3 = _.omit(arg1_63, ["evtName", "iddevice", "idvariable", "deviceid", "variableid", "name", "readonly", "hidden", "bindingid", "bindingname", "type", "description", "snmpTrapEnabled", "$t"]);
    arg1_63[Object.keys($t_3)[0]] = undefined;
    delete arg1_63[Object.keys($t_3)[0]];
    if (typeof $t_3 == "object" && Object.keys($t_3).length == 0) $t_3 = "";
  }
  arg1_63.varName = arg1_63.name;
  arg1_63.type = rh.VariablesTypeMap[arg1_63.type];
  delete arg1_63.name;
  arg1_63.id = arg1_63.deviceid;
  delete arg1_63.deviceid;
  arg1_63.variableId = arg1_63.variableid;
  delete arg1_63.variableid;
  if (typeof arg1_63.$t == "undefined") arg1_63.value = $t_3; else {
    arg1_63.value = arg1_63.$t;
    delete arg1_63.$t;
  }
  return arg1_63;
}
var getAllProjectVariables;
exports.getAllProjectVariables = getAllProjectVariables = function (arg1_64) {
  logger.info("Getting all variables from director.");
  return getAllVariablesFromDirector(function (VariablesTableArg) {
    if (!Array.isArray(VariablesTableArg)) VariablesTableArg = [];
    logger.info("Got " + VariablesTableArg.length + " variables.");
    var value_52 = {};
    var value_53 = {};
    _.each(VariablesTableArg, function (arg1_65) {
      parseVariableObject(arg1_65);
      value_52[arg1_65.id + ":" + arg1_65.variableId] = arg1_65;
      value_53[arg1_65.id] = true;
    });
    exports.VariablesTable = VariablesTableArg;
    exports.VariablesTableIndexed = value_52;
    exports.ItemHasVariables = value_53;
    updateTempRoomHiddenVariables();
    if (arg1_64) arg1_64(exports.VariablesTable);
  });
};
var getAllVariablesQueue = queueAndThrottle.queue({
  queuedFunction: getAllProjectVariables,
  queueName: "getAllVariablesQueue",
  queueStartDelay: 500
});
var getAllVariables;
exports.getAllVariables = getAllVariables = function (arg1_66) {
  getAllVariablesQueue.enqueue(arg1_66);
};
var ZserverResponses = {};
function runGetZigbeeNodeInfo(arg1_67, arg2_21) {
  var value_54;
  if (arg2_21 && arg2_21.devId) value_54 = arg2_21.devId;
  logger.info("Requesting zNode info from director.");
  exports.zigbeeNetInfo = {};
  ZserverResponses = {};
  var items_3 = [];
  if (Array.isArray(value_54)) {
    items_3 = value_54;
  } else {
    items_3 = exports.DeviceZServersTable;
  }
  for (var value_55 = 0; value_55 < items_3.length; value_55++) {
    var value_56 = items_3[value_55];
    ZserverResponses[value_56] = false;
    sendCommand("GetAllZigbeeNodes", {
      iddevice: value_56
    }, true, function (arg1_68, arg2_22) {});
  }
  var value_57 = rh.onWithTimeout(exports, "bZigbeeNodesChanged", function (arg1_69) {
    if (typeof _.find(ZserverResponses, function (arg1_70) {
      return arg1_70 == false;
    }) == "undefined") {
      ZserverResponses = {};
      logger.verbose("Got all zigbee nodes");
      arg1_67(exports.zigbeeNetInfo);
      value_57({
        clear: true,
        removeListener: true
      });
      emitEvent("bZigbeeGotAllNodes", exports.zigbeeNetInfo);
    }
  }, function (arg1_71) {
    ZserverResponses = {};
    logger.verbose("Got most zigbee nodes");
    emitEvent("bZigbeeGotAllNodes", exports.zigbeeNetInfo);
    arg1_67(exports.zigbeeNetInfo);
    value_57({
      clear: true,
      removeListener: true
    });
  }, 10000);
}
exports.updateZigbeeZservers = function () {
  exports.sendCommand("GetZservers", {}, false, function (arg1_72, arg2_23) {
    var value_58 = rh.parseXML(arg2_23);
    var value_59 = {};
    if (value_58 && value_58.c4soap && value_58.c4soap.zservers && value_58.c4soap.zservers.deviceid) {
      value_59 = value_58.c4soap.zservers.deviceid;
      if (!Array.isArray(value_59)) value_59 = [value_59];
      exports.DeviceZServersTable = value_59;
      logger.debug("updateZigbeeZservers zservers: ", value_59);
    } else {
      exports.DeviceZServersTable = [];
      logger.debug("updateZigbeeZservers: no zservers.");
    }
    emitEvent("bZigbeeZserversUpdated", exports.DeviceZServersTable);
  });
};
exports.flogZigbee = function (arg1_73, arg2_24) {
  runGetZigbeeNodeInfo(arg1_73, {
    devId: arg2_24
  });
};
var zigbeeNodeInfoQueue = queueAndThrottle.queue({
  queuedFunction: runGetZigbeeNodeInfo,
  queueName: "getZigbeeNetInfoQueue",
  queueStartDelay: 250,
  queueRestartDelay: 5000
});
var getZigbeeNodeInfo;
exports.getZigbeeNodeInfo = getZigbeeNodeInfo = function (arg1_74, arg2_25) {
  logger.verbose("Enqueuing zigbee request for devid ", arg1_74);
  zigbeeNodeInfoQueue.enqueue(arg2_25, {
    devId: arg1_74
  });
};
exports.zigbeeNetInfo = {};
exports.processZigbeeEvents = function (arg1_75) {
  if (exports.listeners("bZigbeeNodesChanged").length == 1 && exports.listeners("bZigbeeGotAllNodes").length == 1) {
    logger.info("Ignoring zigbee nodes update because nobody is listening.");
    return;
  }
  logger.info("Processing Zigbee node events.");
  arg1_75 = rh.parseXMLinJSON(JSON.parse(JSON.stringify(arg1_75)));
  if (arg1_75.evtName == "OnZigbeeNodesChanged") {
    ZserverResponses[arg1_75.id] = true;
    if (arg1_75.znodes && arg1_75.znodes.znodes) {
      var znodes_2 = arg1_75.znodes.znodes;
      if (!Array.isArray(znodes_2)) znodes_2 = [znodes_2];
      _.each(exports.zigbeeNetInfo, function (arg1_76, arg2_26) {
        if (arg1_76.zserverId == arg1_75.id) delete arg1_76[arg2_26];
      });
      _.each(znodes_2, function (arg1_77, arg2_27) {
        var value_60 = {};
        value_60.address = arg1_77.id_;
        value_60.networkBindingId = null;
        value_60.batteryLevel = null;
        value_60.updatePercentage = null;
        value_60.signalStrengthNode = null;
        value_60.signalStrengthString = "";
        value_60.signalStrength = null;
        value_60.awake = false;
        value_60.online = false;
        value_60.zserverId = -1;
        value_60.firmwareVersion = arg1_77.fw_ver_ || "";
        if (arg1_77.has_battery_level_ == 1) {
          value_60.batteryLevel = arg1_77.battery_level_;
        }
        if (arg1_77.updating_ == 1) value_60.updatePercentage = arg1_77.update_percentage_;
        value_60.signalStrengthString = rh.interpretRSSI(arg1_77.rssi_);
        value_60.signalStrength = arg1_77.rssi_;
        value_60.signalStrengthNode = arg1_77.signal_strength_;
        value_60.awake = arg1_77.awake_ == 1 ? true : false;
        value_60.online = arg1_77.online_ == 1 ? true : false;
        value_60.zserverId = arg1_75.id;
        value_60.fwVer = arg1_77.fw_ver_;
        if (arg1_77.has_battery_level_ == 1) value_60.batteryLevel = arg1_77.battery_level_;
        value_60.lastContact = arg1_77.last_contact_;
        value_60.reboots = arg1_77.reboots_;
        value_60.bootCount = arg1_77.boot_count_;
        value_60.sourceRouteFailures = arg1_77.source_route_failures_;
        value_60.manyToOneRouteFailures = arg1_77.many_to_one_route_failures_;
        exports.zigbeeNetInfo[value_60.address] = value_60;
      });
    }
    emitEvent("bZigbeeNodesChanged", exports.zigbeeNetInfo);
  }
};
var addBindingTypeToItem;
exports.addBindingTypeToItem = addBindingTypeToItem = function (arg1_78) {
  if (!arg1_78) return;
  if (exports.DirectorStatus == "noclients") return;
  var value_61 = exports.ItemTableIndexedByDevice[arg1_78.deviceid];
  if (!value_61) {
    logger.warn("adding a binding to a nonexistant item", arg1_78);
    return;
  }
  if (typeof value_61.bindingTypes == "undefined") {
    value_61.bindingTypes = [];
  }
  var type_2 = arg1_78.type;
  if (arg1_78.addresstype > 0) type_2 = 4;
  var value_62 = rh.BindingTypeMap[type_2];
  if (value_61.bindingTypes.indexOf(value_62) == -1) {
    value_61.bindingTypes.push(value_62);
    exports.Items.update(value_61);
  }
  if (value_61.type == 6) {
    var value_63 = exports.ItemTableIndexedByDevice[value_61.firstProxy];
    if (value_63 && value_63.bindingTypes.indexOf(value_62) == -1) {
      value_63.bindingTypes.push(value_62);
      exports.Items.update(value_63);
    }
  }
  if (value_61.type == 7 && value_61.id != value_61.protocolId) {
    var value_64 = exports.ItemTableIndexedByDevice[value_61.protocolId];
    for (var value_65 = 0; value_65 < value_64.bindingTypes.length; value_65++) {
      var value_66 = value_64.bindingTypes[value_65];
      if (value_61.bindingTypes.indexOf(value_66) == -1) {
        value_61.bindingTypes.push(value_66);
        exports.Items.update(value_61);
      }
    }
  }
};
var emitEventThrottled = _.throttle(emitEvent, 2000, {
  leading: false,
  trailing: true
});
exports.getCodeItems = function (arg1_79, arg2_28, arg3_7) {
  sendCommand("GetCodeItems", {
    iddevice: arg1_79,
    idevent: arg2_28
  }, false, function (arg1_80, arg2_29) {
    if (arg1_80) {
      arg3_7(arg1_80);
      return;
    }
    var c4soap_3 = rh.parser.toJson(arg2_29, {
      sanitize: false,
      object: true,
      coerce: true,
      alwaysArray: ["codeitem", "param"]
    }).c4soap;
    if (!c4soap_3.codeitems) c4soap_3 = []; else if (c4soap_3.codeitems && c4soap_3.codeitems.codeitem) c4soap_3 = c4soap_3.codeitems.codeitem; else c4soap_3 = [];
    arg3_7(null, {
      deviceid: arg1_79,
      eventid: arg2_28,
      codeitem: c4soap_3
    });
  });
};
exports.getCodeItemsAsync = Promise.promisify(exports.getCodeItems);
exports.getAllCodeItems = function (arg1_81) {
  sendCommand("GetAllCodeItems", {}, false, function (arg1_82, arg2_30) {
    if (arg1_82) {
      arg1_81(arg1_82);
      return;
    }
    var c4soap_4 = rh.parser.toJson(arg2_30, {
      sanitize: false,
      object: true,
      coerce: true,
      alwaysArray: ["codeitem", "param"]
    }).c4soap;
    if (!c4soap_4.event_mgr) c4soap_4 = []; else if (c4soap_4.event_mgr.event) c4soap_4 = c4soap_4.event_mgr.event; else c4soap_4 = [];
    if (!Array.isArray(c4soap_4)) c4soap_4 = [c4soap_4];
    arg1_81(null, c4soap_4);
  });
};
exports.getAllCodeItemsAsync = Promise.promisify(exports.getAllCodeItems);
var getVariableMetaData;
exports.getVariableMetaData = getVariableMetaData = function (arg1_83, arg2_31) {
  return _.find(exports.VariablesTable, function (arg1_84) {
    return arg1_84.deviceid == arg1_83 && arg1_84.variableid == arg2_31;
  }) || ({});
};
var modifyVariable;
exports.modifyVariable = modifyVariable = function (arg1_85, arg2_32, arg3_8) {
  var value_67 = "<c4soap name=\"ModifyVariable\" async=\"False\"><param name=\"iddevice\" type=\"number\">{0}</param><param name=\"idvariable\" type=\"number\">{1}</param><param name=\"value\" type=\"string\">{2}</param></c4soap>";
  var value_68 = value_67.format(arg1_85, arg2_32.Name, arg2_32.Value);
  logger.info("modifyvariable " + value_68);
  c4soap(value_68, arg3_8);
};
function paramType(arg1_86) {
  var value_69 = typeof arg1_86;
  if (value_69 === "undefined") return "undefined";
  if (value_69 === "number") {
    if (arg1_86 % 1 == 0) return "number"; else return "float";
  }
  if (value_69 === "boolean") return "bool";
  if (value_69 === "string") {
    if (arg1_86 == "") return "string";
    if (typeof Number(arg1_86) === "number" && Number(arg1_86) % 1 == 0) return "number";
    switch (arg1_86.toLowerCase()) {
      case "true":
      case "yes":
        return "bool";
      case "false":
      case "no":
        return "bool";
      default:
        return "string";
    }
  }
}
var editItemData;
exports.editItemData = editItemData = function (arg1_87, arg2_33, arg3_9) {
  var value_70 = "<c4soap name=\"EditItemData\" async=\"False\"><param name=\"iditem\" type=\"number\">{0}</param><param name=\"data\" type=\"string\"><item><itemdata>{1}</itemdata></item></param></c4soap>";
  var value_71 = value_70.format(arg1_87, arg2_33);
  c4soap(value_71, function (arg1_88, arg2_34) {
    if (arg1_88) {
      arg3_9(arg1_88, null);
      return;
    }
    exports.once("bProjectParsedByBroker", arg3_9);
  });
};
var sendAsyncDeviceCommand;
exports.sendAsyncDeviceCommand = sendAsyncDeviceCommand = function (arg1_89, arg2_35, arg3_10, arg4_3) {
  var value_72 = "<c4soap name=\"SendToDeviceAsync\" session=\"0\" operation=\"RWX\" category=\"composer\"  async=\"True\">" + "<param name=\"iddevice\" type=\"number\">{0}</param><param name=\"data\" type=\"string\">" + "<devicecommand owneridtype=\"\" owneriditem=\"-1\">" + "<command>{1}</command>" + "<params>" + "{2}" + "</params>" + "</devicecommand></param></c4soap>";
  var value_73 = "<param><name>{0}</name><value type=\"{1}\"><static>{2}</static></value></param>";
  var value_74 = "";
  var value_75;
  _.each(arg3_10, function (value_75Arg, arg2_36) {
    if (arg2_36.match(/password/i)) value_75 = value_75Arg;
    if (typeof value_75Arg != "undefined") {
      var value_77 = "";
      if (typeof value_75Arg == "object") {
        if (typeof value_75Arg.type != "undefined" && typeof value_75Arg.value != "undefined") {
          value_77 = value_75Arg.type;
          value_75Arg = value_75Arg.value;
        } else {
          value_75Arg = rh.parser.toXml(value_75Arg, {
            sanitize: true
          });
          value_77 = "XML";
        }
      } else value_77 = paramType(value_75Arg);
      if (value_77 === "bool") {
        if (value_75Arg == true || typeof value_75Arg == "string" && value_75Arg.toLowerCase() == "true") value_75Arg = "True"; else value_75Arg = "False";
      }
      value_74 += value_73.format(arg2_36, value_77, value_75Arg);
    } else {
      value_74 += value_73.format(arg2_36, paramType(""), "");
    }
  });
  var value_76 = value_72.format(arg1_89, arg2_35, value_74);
  logger.info("Sending Async Command ", value_75 ? value_76.replace(value_75, "*********") : value_76);
  c4soap(value_76, arg4_3);
};
exports.sendManagerCommand = function (req_6, arg2_37) {
  var value_78 = req_6.manager_command || "SendToZoneManager";
  var command_3 = req_6.command;
  var value_79 = req_6.params || ({});
  var value_80 = req_6.async || false;
  var value_81 = "<c4soap name=\"" + value_78 + "\" session=\"0\" operation=\"RWX\" category=\"composer\"  async=\"" + value_80 + "\">" + "<param name=\"data\" type=\"string\">" + "<devicecommand owneridtype=\"\" owneriditem=\"-1\">" + "<command>{0}</command>" + "<params>" + "{1}" + "</params>" + "</devicecommand></param></c4soap>";
  var value_82 = "<param><name>{0}</name><value type=\"{1}\"><static>{2}</static></value></param>";
  var value_83 = "";
  _.each(value_79, function (arg1_90, arg2_38) {
    if (typeof arg1_90 != "undefined") {
      var value_85 = "";
      if (typeof arg1_90 == "object") {
        if (typeof arg1_90.type != "undefined" && typeof arg1_90.value != "undefined") {
          value_85 = arg1_90.type;
          arg1_90 = arg1_90.value;
        } else {
          arg1_90 = rh.parser.toXml(arg1_90, {
            sanitize: true
          });
          value_85 = "XML";
        }
      } else value_85 = paramType(arg1_90);
      if (value_85 === "bool") {
        if (arg1_90 == true || typeof arg1_90 == "string" && arg1_90.toLowerCase() == "true") arg1_90 = "True"; else arg1_90 = "False";
      }
      value_83 += value_82.format(arg2_38, value_85, arg1_90);
    } else {
      value_83 += value_82.format(arg2_38, paramType(""), "");
    }
  });
  var value_84 = value_81.format(command_3, value_83);
  logger.info("Sending Manager Command ", value_84);
  return c4soapAsync(value_84);
};
var sendDeviceCommand;
exports.sendDeviceCommand = sendDeviceCommand = function (arg1_91, arg2_39, arg3_11, arg4_4) {
  var value_86 = "<c4soap name=\"SendToDevice\" session=\"0\" operation=\"RWX\" category=\"composer\"  async=\"False\">" + "<param name=\"iddevice\" type=\"number\">{0}</param><param name=\"data\" type=\"string\">" + "<devicecommand owneridtype=\"\" owneriditem=\"-1\">" + "<command>{1}</command>" + "<params>" + "{2}" + "</params>" + "</devicecommand></param></c4soap>";
  var value_87 = "<param><name>{0}</name><value type=\"{1}\"><static>{2}</static></value></param>";
  var value_88 = "";
  var value_89;
  _.each(arg3_11, function (value_89Arg, arg2_40) {
    if (arg2_40.match(/password/i)) value_89 = value_89Arg;
    if (typeof value_89Arg != "undefined") {
      var value_91 = "";
      if (typeof value_89Arg == "object") {
        if (typeof value_89Arg.type != "undefined" && typeof value_89Arg.value != "undefined") {
          value_91 = value_89Arg.type;
          value_89Arg = value_89Arg.value;
        } else {
          value_89Arg = rh.parser.toXml(value_89Arg, {
            sanitize: true
          });
          value_91 = "XML";
        }
      } else value_91 = paramType(value_89Arg);
      if (value_91 === "bool") {
        if (value_89Arg == true || typeof value_89Arg == "string" && value_89Arg.toLowerCase() == "true") value_89Arg = "True"; else value_89Arg = "False";
      }
      value_88 += value_87.format(arg2_40, value_91, value_89Arg);
    } else {
      value_88 += value_87.format(arg2_40, paramType(""), "");
    }
  });
  var value_90 = value_86.format(arg1_91, arg2_39, value_88);
  c4soap(value_90, arg4_4, value_89);
};
var sendCommand;
exports.sendCommand = sendCommand = function (arg1_92, arg2_41, arg3_12, arg4_5) {
  var value_92 = ("<c4soap name=\"{0}\" async=\"{1}\">").format(arg1_92, arg3_12 ? "True" : "False");
  var value_93 = "</c4soap>";
  var value_94 = "<param name=\"{0}\" type=\"{1}\">{2}</param>";
  var value_95 = "";
  _.each(arg2_41, function (arg1_93, arg2_42) {
    if (typeof arg1_93 != "undefined") {
      var value_97 = "";
      if (typeof arg1_93 == "object") {
        if (typeof arg1_93.type != "undefined" && typeof arg1_93.value != "undefined") {
          value_97 = arg1_93.type;
          arg1_93 = arg1_93.value;
        } else {
          arg1_93 = rh.parser.toXml(arg1_93, {
            sanitize: true
          });
          value_97 = "XML";
        }
      } else value_97 = paramType(arg1_93);
      if (value_97 === "bool") {
        if (arg1_93 == true || typeof arg1_93 == "string" && arg1_93.toLowerCase() == "true") arg1_93 = "True"; else arg1_93 = "False";
      }
      if (value_97 == "string") {
        value_95 += value_94.format(arg2_42, value_97, _.escape(arg1_93));
      } else if (value_97 == "literal") {
        value_95 += value_94.format(arg2_42, "string", arg1_93);
      } else {
        value_95 += value_94.format(arg2_42, value_97, arg1_93);
      }
    } else {
      value_95 += value_94.format(arg2_42, paramType(""), "");
    }
  });
  var value_96 = value_92 + value_95 + value_93;
  c4soap(value_96, arg4_5);
  return value_96;
};
exports.sendCommandPromise = Promise.promisify(exports.sendCommand);
exports.sendDeviceCommandPromise = Promise.promisify(exports.sendDeviceCommand);
exports.sendAsyncDeviceCommandPromise = Promise.promisify(exports.sendAsyncDeviceCommand);
var getProject;
exports.getProject = getProject = function (arg1_94, arg2_43) {
  logger.info("enqueuing getProject request.");
  projectParseQueue.enqueue(arg1_94);
};
function AbortedParseError() {
  this.message = "Aborted Parsing of Project";
  this.name = "AbortedParseError";
}
util.inherits(AbortedParseError, Error);
function ExecuteParseProjectQueue(arg1_95) {
  changeDirectorStatus("parsing");
  itemChangedQueue.pause();
  itemChangedQueue.tasks = [];
  logger.info("Getting items");
  if (c4soapevents && c4soapevents.resetWatchdog) c4soapevents.resetWatchdog(true, config.get("projectParseWatchdog") * 1000);
  Promise.resolve().then(function () {
    var value_98 = 16384;
    return exports.updateDirectorInfo().then(function () {
      if (exports.DirectorStatus == "initializing") return Promise.reject(new AbortedParseError());
      return c4soapAsync("<c4soap name=\"GetItems\" async=\"False\"><param name=\"filter\" type=\"number\">" + value_98 + "</param></c4soap>");
    });
  }).then(function (arg1_96) {
    if (exports.DirectorStatus == "initializing") return Promise.reject(new AbortedParseError());
    return new Promise(function (resolve_4, reject_4) {
      parseProject(arg1_96, function () {
        if (exports.DirectorStatus == "initializing") return reject_4(new AbortedParseError());
        logger.info("Getting device bindings");
        bindingManager.initializeBindings().then(function () {
          if (exports.DirectorStatus == "initializing") return reject_4(new AbortedParseError());
          networkBindingManager.initializeNetworkBindings().then(function () {
            projectParsed = true;
            if (arg1_95) setImmediate(arg1_95);
            itemChangedQueue.resume();
            changeDirectorStatus("connected");
            resolve_4();
          });
        });
      });
    });
  }).catch(AbortedParseError, function (error_6) {
    logger.warn("Started a new project parse during the last one.  Aborting the first project parse.");
  }).catch(function (error_7) {
    logger.warn("GetProject error:", error_7, "\nRetrying in 10 seconds.");
    emitEvent("ProjectParseError", {
      error: error_7
    });
    if (arg1_95) setImmediate(function () {
      arg1_95(error_7);
    });
    setImmediate(function () {
      changeDirectorStatus("disconnected");
    });
  });
}
var projectParseQueue = queueAndThrottle.queue({
  queuedFunction: ExecuteParseProjectQueue,
  queueName: "parseProjectQueue",
  queueStartDelay: 5000
});
var itemTypes = {
  1: "root",
  2: "site",
  3: "building",
  4: "floor",
  5: "room",
  6: "device",
  7: "device",
  8: "room",
  9: "agent"
};
var deviceOrder, roomOrder, siteOrder, buildingOrder, floorOrder;
function parseProjectItem(arg1_97) {
  exports.ProjectProperties = _.clone(arg1_97.itemdata);
  _.each(exports.ProjectProperties, function (arg1_98, arg2_44) {
    if (typeof arg1_98 == "object" && _.isEmpty(arg1_98)) exports.ProjectProperties[arg2_44] = null;
    if (arg2_44 == "project_version") updateProjectVersion(exports.ProjectProperties[arg2_44]);
    if (arg2_44 == "project_info") {
      var arg1_98_2 = arg1_98;
      if (typeof arg1_98_2.tab != "undefined" && typeof arg1_98_2.tab.length == "undefined") arg1_98_2.tab = [arg1_98_2.tab];
      _.each(arg1_98_2.tab, function (arg1_99) {
        if (typeof arg1_99.entry.length == "undefined") arg1_99.entry = [arg1_99.entry];
      });
    }
  });
  exports.SystemRoot = arg1_97.id;
  arg1_97.name = arg1_97.name || "New Project";
  exports.ProjectName = arg1_97.name;
}
var parseProjectCount = 0;
exports.RoomList = [];
function parseProject(arg1_100, arg2_45) {
  logger.info("ParseProject", parseProjectCount++);
  var value_99 = "<xml attribute=\"\"/>";
  var value_100 = rh.parser.toJson(value_99, {
    sanitize: false,
    object: true,
    coerce: true
  });
  assert.ok(value_100.attribute != "", "Parser coercion passed.");
  exports.SystemRoot = null;
  exports.DeviceZServersTable = [];
  exports.RoomList = [];
  try {
    exports.parsedProject = rh.parser.toJson(arg1_100, {
      sanitize: false,
      object: true,
      coerce: true,
      unescapeEverything: true,
      excludeTags: rh.ItemExcludeTags
    });
    if (exports.parsedProject.c4soap.$t == "Password required") {
      emitEvent("ProjectParseError", {
        error: "Password Protected Project.  Password required."
      });
      return;
    }
    var item_2 = exports.parsedProject.c4soap.systemitems.item;
    exports.DeviceData = {};
    if (exports.parsedProject.c4soap.systemitems.config_data_files) {
      var config_data_files_2 = exports.parsedProject.c4soap.systemitems.config_data_files;
      if (config_data_files_2.config_data_file) config_data_files_2 = config_data_files_2.config_data_file;
      logger.info("Found compact project representation.  Caching devicedata.");
      for (var value_101 = 0; value_101 < config_data_files_2.length; value_101++) {
        exports.DeviceData[config_data_files_2[value_101].device_data_ref] = config_data_files_2[value_101].devicedata;
      }
    }
    var items_4 = [];
    if (typeof item_2.subitems == "undefined") {
      logger.warn("Empty project.");
      logger.debug(arg1_100);
    }
    exports.Items.reset(exports);
    addItemToItemsTable(item_2, null, null, null, null, null);
    var items_5 = [];
    if (item_2.subitems && item_2.subitems.item) {
      if (Array.isArray(item_2.subitems.item)) {
        items_5 = item_2.subitems.item;
      } else {
        items_5 = [item_2.subitems.item];
      }
    }
    var value_102;
    _.each(items_5, function (value_102Arg) {
      if (value_102Arg.type == "2") {
        items_4.push(value_102Arg);
      }
      if (value_102Arg.type == "9") {
        value_102 = value_102Arg;
        addItemToItemsTable(value_102, null, null, null, null, null);
      }
    });
    value_102 = {
      type: 9,
      typeName: "agent",
      name: "variables",
      id: 100001,
      parentId: 1
    };
    addItemToItemsTable(value_102, null, null, null, null, null);
    value_102 = {
      type: 9,
      typeName: "agent",
      name: "delay",
      id: 100000,
      parentId: 1
    };
    addItemToItemsTable(value_102, null, null, null, null, null);
    var callback_11 = function (arg1_101) {
      var items_8 = [];
      if (typeof arg1_101.subitems !== "undefined" && arg1_101.subitems != 0) items_8 = arg1_101.subitems.item; else return items_8;
      if (typeof arg1_101.subitems.item.length == "undefined") items_8 = [items_8];
      return items_8;
    };
    siteOrder = 1;
    for (var value_103 = 0; value_103 < items_4.length; value_103++) {
      var value_104 = items_4[value_103];
      addItemToItemsTable(value_104, value_104, null, null, null, 0);
      var value_105 = callback_11(value_104);
      buildingOrder = 1;
      for (var value_106 = 0; value_106 < value_105.length; value_106++) {
        var value_107 = value_105[value_106];
        addItemToItemsTable(value_107, value_104, value_107, null, null, value_104.id);
        var items_6 = [];
        items_6 = callback_11(value_107);
        floorOrder = 1;
        for (var value_108 = 0; value_108 < items_6.length; value_108++) {
          var value_109 = items_6[value_108];
          addItemToItemsTable(value_109, value_104, value_107, value_109, null, value_107.id);
          var value_110 = callback_11(value_109);
          roomOrder = 1;
          for (var value_111 = 0; value_111 < value_110.length; value_111++) {
            var value_112 = value_110[value_111];
            exports.RoomList.push(value_112.id);
            addItemToItemsTable(value_112, value_104, value_107, value_109, value_112, value_109.id);
            var items_7 = [];
            items_7 = callback_11(value_112);
            for (var value_113 = 0; value_113 < items_7.length; value_113++) {
              value_102 = items_7[value_113];
              addItemToItemsTable(value_102, value_104, value_107, value_109, value_112, value_112.id);
              if (value_102.subitems && value_102.subitems.item) {
                var item_3 = value_102.subitems.item;
                if (!Array.isArray(item_3)) {
                  item_3 = [value_102.subitems.item];
                }
                for (var value_114 = 0; value_114 < item_3.length; value_114++) {
                  var value_115 = item_3[value_114];
                  addItemToItemsTable(value_115, value_104, value_107, value_109, value_112, value_102.id);
                }
              }
            }
          }
        }
      }
    }
    exports.Items.updateDeviceOrder();
    exports.getProjectItem(function () {
      emitEvent("bProjectParsedByBroker", {});
      updateDirectorInfo();
      updateDisabledControllers();
      updateTempRoomHiddenVariables();
      if (arg2_45) arg2_45(null, "success");
    });
  } catch (error_8) {
    logger.warn("Error parsingProject. ", error_8.stack);
    emitEvent("ProjectParseError", {
      error: error_8.message,
      detail: error_8.stack
    });
    if (arg2_45) arg2_45(error_8.message);
  }
}
exports.checkIsLocked = function () {
  return exports.sendCommandPromise("IsProjectLocked", {}, false).then(function (arg1_102) {
    var value_116 = rh.parseXML(arg1_102);
    if (value_116 && value_116.c4soap && value_116.c4soap.hasOwnProperty("$t")) {
      exports.gIsLocked = rh.stringToBoolean(value_116.c4soap.$t);
    }
  });
};
var updateDirectorInfo;
exports.updateDirectorInfo = updateDirectorInfo = function (arg1_103) {
  return exports.sendCommandPromise("GetDirectorInfo", {}, false).then(function (arg1_104) {
    var value_117 = rh.parseXML(arg1_104);
    var value_118 = {};
    if (value_117 && value_117.c4soap && value_117.c4soap.directorinfo) {
      value_118 = value_117.c4soap.directorinfo;
    }
    exports.directorUuid = value_118.uuid;
    exports.directorName = value_118.name;
    exports.directorId = value_118.devId;
    exports.directorItem = exports.ItemTableIndexedByDevice[value_118.devId];
    return exports.sendCommandPromise("GetLocalAddress", {}, false);
  }).then(function (arg1_105) {
    var value_119 = rh.parseXML(arg1_105);
    if (value_119 && value_119.c4soap) {
      if (!config.get("directorIP")) {
        config.set("currentDirectorIP", value_119.c4soap.$t);
      } else {
        config.set("currentDirectorIP", config.get("directorIP"));
      }
      logger.info("Got director IP: ", config.get("currentDirectorIP"));
    }
    return getVersionInfo(function (arg1_106) {
      exports.directorVersion = arg1_106.Director.version.split(".");
    });
  }).then(function () {
    if (arg1_103) arg1_103();
  });
};
var updateDisabledControllers;
exports.updateDisabledControllers = updateDisabledControllers = function () {
  var value_120 = sift({
    type: 7,
    proxy: /(control4_hc|controller)/
  }, exports.ItemTable);
  return Promise.map(value_120, function (arg1_107) {
    return exports.sendDeviceCommandPromise(arg1_107.id, "GET_CONTROLLER_DISABLED", {}).then(function (arg1_108) {
      var value_121 = rh.parseXML(arg1_108);
      arg1_107.controller_disabled = value_121.c4soap.result[1];
    });
  });
};
var getTimezoneAndLocale;
exports.getTimezoneAndLocale = getTimezoneAndLocale = function (arg1_109) {
  async.parallel([function (arg1_110) {
    getProjectLocale(function (LocaleInfoArg) {
      exports.LocaleInfo = LocaleInfoArg;
      arg1_110();
    });
  }, function (arg1_111) {
    getProjectTimezone(function (TimezoneArg) {
      exports.Timezone = TimezoneArg;
      arg1_111();
    });
  }], function (arg1_112, arg2_46) {
    logger.info("Timezone Locale Initialized.");
    if (arg1_109) arg1_109();
    emitEvent("bTimezoneLocaleInitialized", {});
  });
};
var addItemToItemsTable = function (arg1_113, arg2_47, arg3_13, arg4_6, arg5, arg6) {
  var value_122 = getItemTableEntry(arg1_113, arg2_47, arg3_13, arg4_6, arg5, arg6);
  exports.Items.build(value_122);
};
var db = new loki("director");
class ItemsClass extends events.EventEmitter {
  constructor() {
    super();
    this.ItemTableIndexedByDevice = {};
    this.ItemTable = [];
    var value_123 = this;
    this.projectItems = db.addCollection("projectItems", {
      unique: ["id"],
      indices: ["type", "roomId", "protocolId", "proxy", "name", "control", "filename", "proxyOrder", "typeName"]
    });
    value_123.projectItems.on("insert", arg1_114 => {
      value_123.ItemTableIndexedByDevice[arg1_114.id] = arg1_114;
      value_123.emit("insert", arg1_114);
    });
    value_123.projectItems.on("update", arg1_115 => {
      value_123.emit("update", arg1_115);
    });
    value_123.projectItems.on("delete", arg1_116 => {
      delete value_123.ItemTableIndexedByDevice[arg1_116.id];
      value_123.emit("delete", arg1_116);
    });
  }
  ["insert"](arg1_117) {
    var value_124 = -1;
    var value_125 = this.ItemTable.length - 1;
    var value_126 = null;
    while (value_124 == -1 && value_125 >= 0) {
      value_126 = this.ItemTable[value_125];
      if (arg1_117.type == 7 && arg1_117.protocolId == arg1_117.id || arg1_117.type == 6) {
        if (arg1_117.roomId == value_126.roomId) value_124 = value_125;
      } else if (arg1_117.type == 7) {
        if (arg1_117.protocolId == value_126.protocolId) {
          if (arg1_117.protocolId == value_126.id) {
            value_124 = value_125;
          } else if (arg1_117.id > value_126.id) {
            value_124 = value_125;
          } else {
            throw new Error("out of order proxy item go around again.");
          }
        } else if (arg1_117.protocolId == value_126.id) {
          value_124 = value_125;
        }
      } else if (itemTypes[arg1_117.type] == "room" && arg1_117.floorId == value_126.floorId) {
        value_124 = value_125;
      } else if (itemTypes[arg1_117.type] == "floor" && arg1_117.buildingId == value_126.buildingId) {
        value_124 = value_125;
      } else if (itemTypes[arg1_117.type] == "building" && arg1_117.siteId == value_126.siteId) {
        value_124 = value_125;
      } else if (itemTypes[arg1_117.type] == "site") {
        if (arg1_117.siteId == value_126.siteId || arg1_117.parentId == value_126.parentId) {
          value_124 = value_125;
        }
      }
      if (value_124 == -1) value_125--;
    }
    this.ItemTable.splice(value_124 + 1, 0, arg1_117);
    this.updateDeviceOrder(true);
    this.projectItems.insert(arg1_117);
  }
  ["updateDeviceOrder"](arg1_118) {
    var value_127 = 1;
    var value_128 = 1;
    var value_129 = 1;
    var value_130 = 1;
    var value_131 = 1;
    var value_132 = 1;
    var length_2 = this.ItemTable.length;
    for (var value_133 = 0; value_133 < length_2; value_133++) {
      let value_135 = false;
      var value_134 = this.ItemTable[value_133];
      if (value_134.capabilities && value_134.capabilities.UI) {
        delete value_134.capabilities.UI;
        value_135 = true;
      }
      if (value_134.type == 6 || value_134.type == 7 && value_134.id == value_134.protocolId) {
        value_132 = 1;
      }
      if (value_134.type == 7) {
        if (value_132 == 1 && value_134.protocolId != value_134.id) {
          if (this.ItemTableIndexedByDevice[value_134.protocolId].firstProxy != value_134.id) {
            this.ItemTableIndexedByDevice[value_134.protocolId].firstProxy = value_134.id;
          }
        }
        let value_136 = value_127++;
        if (value_136 != value_134.deviceOrder) {
          value_134.deviceOrder = value_136;
          value_135 = true;
        }
        let value_137 = value_132++;
        if (value_134.proxyOrder != value_137) {
          value_134.proxyOrder = value_137;
          value_135 = true;
        }
      } else if (itemTypes[value_134.type] == "site") {
        let value_138 = value_128++;
        if (value_134.siteOrder != value_138) {
          value_134.siteOrder = value_138;
          value_135 = true;
        }
        value_129 = 1;
      } else if (itemTypes[value_134.type] == "building") {
        let value_139 = value_129++;
        if (value_134.buildingOrder != value_139) {
          value_134.buildingOrder = value_139;
          value_135 = true;
        }
        value_130 = 1;
      } else if (itemTypes[value_134.type] == "floor") {
        let value_140 = value_130++;
        if (value_134.floorOrder != value_140) {
          value_134.floorOrder = value_140;
          value_135 = true;
        }
        value_131 = 1;
      } else if (itemTypes[value_134.type] == "room") {
        let value_141 = value_131++;
        if (value_134.roomOrder != value_141) {
          value_134.roomOrder = value_141;
          value_135 = true;
        }
        value_127 = 1;
      }
      if (value_135 && !arg1_118) {
        this.update(value_134);
      }
    }
  }
  ["build"](arg1_119) {
    if (!this.ItemTable) this.ItemTable = [];
    this.ItemTable.push(arg1_119);
    this.projectItems.insert(arg1_119);
  }
  ["remove"](arg1_120) {
    let value_142 = this.ItemTable.indexOf(this.ItemTableIndexedByDevice[arg1_120]);
    if (value_142 != -1) this.ItemTable.splice(value_142, 1);
    this.projectItems.removeWhere({
      id: arg1_120
    });
  }
  ["update"](arg1_121) {
    if (arg1_121 && arg1_121.meta) {
      this.projectItems.update(arg1_121);
    }
  }
  ["reset"](arg1_122) {
    this.projectItems.clear();
    this.ItemTableIndexedByDevice = {};
    this.ItemTable = [];
    arg1_122.ItemTable = this.ItemTable;
    arg1_122.ItemTableIndexedByDevice = this.ItemTableIndexedByDevice;
  }
}
exports.Items = new ItemsClass();
exports.Items.on("insert", function (arg1_123) {
  exports.emit("bItemInserted", arg1_123);
  ev.processRaw("bItemInserted", arg1_123);
});
exports.Items.on("update", function (arg1_124) {
  exports.emit("bItemUpdated", arg1_124);
  ev.processRaw("bItemUpdated", arg1_124);
});
exports.Items.on("delete", function (arg1_125) {
  exports.emit("bItemDeleted", arg1_125);
  ev.processRaw("bItemDeleted", arg1_125);
});
exports.ItemTable = exports.Items.ItemTable;
exports.ItemTableIndexedByDevice = exports.Items.ItemTableIndexedByDevice;
var projectItems = exports.Items.projectItems;
router.get("/api/v1/benchmark", rh.requireAuth("/director-readonly"), function (req_7, res_6) {
  function helper() {
    var length_3 = exports.ItemTable.length;
    let value_148 = 0;
    for (let value_149 = 0; value_149 < length_3; value_149++) {
      let id_2 = exports.ItemTable[value_149].id;
      value_148 += id_2;
    }
  }
  function helper_2() {
    let value_150 = 0;
    for (let value_151 = 0; value_151 < exports.ItemTable.length; value_151++) {
      let value_152 = projectItems.by("id", 6);
      value_150 += value_152.id;
    }
  }
  function helper_3() {
    let value_153 = 0;
    for (let value_154 = 0; value_154 < exports.ItemTable.length; value_154++) {
      value_153 += exports.ItemTableIndexedByDevice[6].id;
    }
  }
  function helper_4() {
    let value_155 = 0;
    for (let value_156 = 0; value_156 < exports.ItemTable.length; value_156++) {
      let value_157 = projectItems.by("id", 6);
      value_155 += value_157.id;
    }
  }
  function helper_5() {
    let value_158 = 0;
    for (let value_159 = 0; value_159 < exports.ItemTable.length; value_159++) {
      let value_160 = exports.ItemTableIndexedByDevice[6];
      value_158 += value_160.id;
    }
  }
  console.time("iterateItems");
  for (let value_143 = 0; value_143 < 100000; value_143++) {
    helper();
  }
  console.timeEnd("iterateItems");
  console.time("iterateLokiItems");
  for (let value_144 = 0; value_144 < 100000; value_144++) {
    helper_2();
  }
  console.timeEnd("iterateLokiItems");
  console.time("iterateItemsIndexed");
  for (let value_145 = 0; value_145 < 100000; value_145++) {
    helper_3();
  }
  console.timeEnd("iterateItemsIndexed");
  console.time("iterateLokiItemsIndexed");
  for (let value_146 = 0; value_146 < 100000; value_146++) {
    helper_4();
  }
  console.timeEnd("iterateLokiItemsIndexed");
  console.time("iterateLokiItemsIndexedProperty");
  for (let value_147 = 0; value_147 < 100000; value_147++) {
    helper_5();
  }
  console.timeEnd("iterateLokiItemsIndexedProperty");
  res_6.send({});
});
router.get("/api/v1/testloki", function (req_8, res_7) {
  var value_161 = null;
  var SUBSCRIPTIONCLIENT_3 = req_8.query.SUBSCRIPTIONCLIENT;
  if (SUBSCRIPTIONCLIENT_3) {
    var value_161 = ev.addSubscription({
      route: req_8.baseUrl + req_8.path,
      url: req_8.originalUrl
    });
    var subscriptionId_3 = value_161.initSubscription(req_8);
    var callback_12 = function (arg1_126) {
      value_161.emitToClient(arg1_126);
    };
    value_161.on("end", function () {
      logger.info("Ending item subscription");
      exports.Items.removeListener("insert", callback_12);
      exports.Items.removeListener("update", callback_12);
      exports.Items.removeListener("delete", callback_12);
    });
    value_161.on("start", function () {
      logger.info("Starting item subscription");
      exports.Items.on("insert", callback_12);
      exports.Items.on("update", callback_12);
      exports.Items.on("delete", callback_12);
    });
    value_161.init(SUBSCRIPTIONCLIENT_3);
    res_7.send({
      subscriptionId: subscriptionId_3
    });
  }
});
router.get("/api/v1/testloki/html", rh.genericSubscription);
function getProxiesCategories(arg1_127, arg2_48) {
  var items_9 = [];
  var value_162;
  for (let value_166 = 0; value_166 < arg1_127.length; value_166++) {
    value_162 = config.categories.MapByProxy[arg1_127[value_166]];
    if (value_162) {
      for (let value_167 = 0; value_167 < value_162.length; value_167++) {
        if (items_9.indexOf(value_162[value_167]) == -1) items_9.push(value_162[value_167]);
      }
    } else {
      var keys_2 = Object.keys(config.categories.MapByWildcard);
      for (let value_168 = 0; value_168 < keys_2.length; value_168++) {
        var value_163 = keys_2[value_168];
        var value_164 = "";
        if (typeof arg1_127[value_166] == "object") value_164 = arg1_127[value_166].name; else value_164 = arg1_127[value_166];
        if (value_164.indexOf(value_163) == 0) {
          value_162 = config.categories.MapByWildcard[keys_2[value_168]];
          if (value_162) {
            for (let value_169 = 0; value_169 < value_162.length; value_169++) {
              if (items_9.indexOf(value_162[value_169]) == -1) items_9.push(value_162[value_169]);
            }
          }
        }
      }
    }
  }
  if (arg2_48) {
    var value_165 = config.categories.MapByControl[arg2_48];
    if (value_165) for (let value_170 = 0; value_170 < value_165.length; value_170++) if (items_9.indexOf(value_165[value_170]) == -1) items_9.push(value_165[value_170]);
  }
  return items_9;
}
var getItemTableEntry;
exports.getItemTableEntry = getItemTableEntry = function () {
  var value_171, value_172, value_173, value_174, value_175, value_176, value_177, value_178, value_179, value_180, value_181, value_182 = null;
  var value_183 = 1;
  var value_184 = null;
  var Array_2 = new Array(arguments.length);
  for (var value_185 = 0; value_185 < Array_2.length; ++value_185) {
    Array_2[value_185] = arguments[value_185];
  }
  if (Array_2.length == 2) {
    value_184 = Array_2[0];
    value_183 = Array_2[1];
    let value_204 = exports.ItemTableIndexedByDevice[value_183];
    if (value_204) {
      value_171 = value_204.siteId;
      value_172 = value_204.siteName;
      value_173 = value_204.buildingId;
      value_174 = value_204.buildingName;
      value_175 = value_204.floorId;
      value_176 = value_204.floorName;
      value_177 = value_204.roomId;
      value_179 = value_204.roomName;
    }
  } else {
    value_184 = Array_2[0];
    if (Array_2[1]) {
      value_172 = Array_2[1].name;
      value_171 = Array_2[1].id;
    }
    if (Array_2[2]) {
      value_174 = Array_2[2].name;
      value_173 = Array_2[2].id;
    }
    if (Array_2[3]) {
      value_176 = Array_2[3].name;
      value_175 = Array_2[3].id;
    }
    if (Array_2[4]) {
      value_179 = Array_2[4].name;
      value_177 = Array_2[4].id;
      value_178 = Array_2[4].roomHidden;
    }
    value_183 = Array_2[5];
  }
  var value_186 = null;
  if (!value_184.devicedata && value_184.itemdata && exports.DeviceData[value_184.device_data_ref]) {
    value_184.devicedata = exports.DeviceData[value_184.device_data_ref];
  }
  var state_2 = value_184.state;
  if (typeof state_2 == "undefined") state_2 = ""; else {}
  var value_187 = {};
  if (value_184.devicedata && value_184.devicedata.capabilities) value_187 = value_184.devicedata.capabilities;
  var value_188;
  if (value_187 && value_187.UI) {
    value_188 = value_187.UI;
  }
  if (value_184.devicedata && value_184.devicedata.version) value_180 = value_184.devicedata.version;
  if (value_184.devicedata && value_184.devicedata.created) value_181 = value_184.devicedata.created;
  if (value_184.devicedata && value_184.devicedata.modified) value_182 = value_184.devicedata.modified;
  var value_189 = {};
  if (value_184.devicedata && value_184.devicedata.config) value_189 = value_184.devicedata.config;
  var value_190;
  if (value_184.devicedata && value_184.devicedata.config && value_184.devicedata.config.properties) {
    value_190 = true;
  }
  var value_191 = null;
  if (value_184.devicedata && value_184.devicedata.control) {
    value_191 = value_184.devicedata.control;
  }
  var value_192 = "";
  if (value_184.itemdata && value_184.itemdata.config_data_file) {
    value_192 = value_184.itemdata.config_data_file;
  }
  var value_193 = "";
  if (value_184.devicedata && value_184.devicedata.model) {
    value_193 = value_184.devicedata.model;
  }
  var value_194 = "";
  if (value_184.devicedata && value_184.devicedata.manufacturer) {
    value_194 = value_184.devicedata.manufacturer;
  }
  var value_195;
  if (value_184.devicedata && value_184.devicedata.events) {
    value_195 = value_184.devicedata.events;
    if (value_195 && value_195.event) {
      value_195 = value_195.event;
      if (!Array.isArray(value_195)) value_195 = [value_195];
    }
  }
  var value_196;
  if (value_184.devicedata && value_184.devicedata.commands) {
    value_196 = value_184.devicedata.commands;
    if (value_196 && value_196.event) {
      value_196 = value_196.event;
      if (!Array.isArray(value_196)) value_196 = [value_196];
    }
  }
  var value_197;
  if (value_184.devicedata && value_184.devicedata.conditionals) {
    value_197 = value_184.devicedata.conditionals;
    if (value_197 && value_197.event) {
      value_197 = value_197.event;
      if (!Array.isArray(value_197)) value_197 = [value_197];
    }
  }
  var items_10 = [];
  var items_11 = [];
  if (value_184.devicedata) {
    if (value_184.devicedata.proxy == "") {
      items_10 = [];
    }
    var items_12 = [];
    if (value_184.devicedata.proxy && value_184.devicedata.proxy.$t) {
      items_12.push(value_184.devicedata.proxy);
    }
    if (value_184.devicedata && value_184.devicedata.proxies && value_184.devicedata.proxies.proxy) {
      items_12 = value_184.devicedata.proxies.proxy;
      if (!Array.isArray(items_12)) items_12 = [items_12];
    }
    _.each(items_12, function (arg1_128) {
      if (arg1_128.$t) {
        items_10.push(arg1_128.$t);
        if (items_12.length == 1) arg1_128.proxybindingid = arg1_128.proxybindingid || 5001;
        if (arg1_128.proxybindingid) {
          items_11.push({
            name: arg1_128.name,
            proxybindingid: arg1_128.proxybindingid,
            smallSource: arg1_128.image_source,
            smallImage: arg1_128.small_image,
            largeSource: arg1_128.image_source,
            largeImage: arg1_128.large_image,
            proxy: arg1_128.$t
          });
        }
      } else {
        items_10.push(arg1_128);
      }
    });
  } else {
    value_184.devicedata = {};
  }
  if (Array.isArray(value_192)) value_192 = value_192[0];
  var value_198 = value_192.split(/\./)[0];
  if (items_10 && items_10[0]) value_198 = items_10[0];
  if (value_184.devicedata && value_184.devicedata.small) {
    var value_199 = "composer";
    var value_200 = "";
    var value_201 = "composer";
    var value_202 = "";
    if (value_184.devicedata.small && value_184.devicedata.small.$t) {
      value_200 = value_184.devicedata.small.$t;
      value_199 = value_184.devicedata.small.image_source;
    } else {
      value_200 = value_184.devicedata.small;
    }
    if (value_184.devicedata.large && value_184.devicedata.large.$t) {
      value_202 = value_184.devicedata.large.$t;
      value_201 = value_184.devicedata.large.image_source;
    } else {
      value_202 = value_184.devicedata.large;
    }
    if (items_11.length == 0) {
      items_11.push({
        name: value_198,
        smallImage: value_200,
        smallSource: value_199,
        largeImage: value_202,
        largeSource: value_201
      });
      if (Array.isArray(items_10) && items_10.indexOf(value_198) == -1) {
        items_10.push(value_198);
      }
    }
    if (items_11[0] && typeof items_11[0].largeImage == "undefined") items_11[0].largeImage = value_202;
    if (items_11[0] && typeof items_11[0].smallImage == "undefined") items_11[0].smallImage = value_200;
    if (items_11[0] && typeof items_11[0].largeSource == "undefined") items_11[0].largeSource = value_201;
    if (items_11[0] && typeof items_11[0].smallSource == "undefined") items_11[0].smallSource = value_199;
  }
  var items_13 = [];
  if ((/zserver enabled=\"1\"/gm).exec(state_2)) {
    logger.info("found zserver ", value_184.id);
    if (exports.DeviceZServersTable.indexOf(value_184.id) == -1) exports.DeviceZServersTable.push(value_184.id);
  }
  if (value_184.type == 7) {
    let id_3 = value_184.id;
    let name_2 = value_184.name;
    let value_192_2 = value_192;
    let value_191_2 = value_191;
    let value_205 = exports.ItemTableIndexedByDevice[value_183];
    if (value_183 != value_177) {
      id_3 = value_183;
      name_2 = value_205.name;
      value_192_2 = value_205.filename;
      value_191_2 = value_205.control;
    }
    var value_203 = getProxiesCategories(items_10, value_191);
    value_186 = {
      type: value_184.type,
      typeName: itemTypes[value_184.type],
      name: value_184.name,
      parentId: value_183,
      id: value_184.id,
      filename: value_192,
      proxy: value_198,
      proxies: items_10,
      proxyOrder: 1,
      proxyMeta: items_11,
      categories: value_203,
      state: state_2,
      siteId: value_171,
      siteName: value_172,
      buildingId: value_173,
      buildingName: value_174,
      floorId: value_175,
      floorName: value_176,
      roomId: value_177,
      roomName: value_179,
      roomHidden: value_178,
      largeImage: value_184.devicedata.large,
      smallImage: value_184.devicedata.small,
      protocolId: id_3,
      protocolName: name_2,
      protocolFilename: value_192_2,
      capabilities: value_187,
      UI: value_188,
      config: value_189,
      events: value_195,
      commands: value_196,
      conditionals: value_197,
      bindingTypes: items_13,
      hasProperties: value_190,
      control: value_191,
      version: value_180,
      created: value_181,
      modified: value_182,
      model: value_193,
      manufacturer: value_194,
      protocolControl: value_191_2
    };
    return value_186;
  } else if (itemTypes[value_184.type] == "room") {
    items_13 = [];
    value_178 = false;
    let value_206 = false;
    state_2 = value_184.state;
    if (typeof state_2 == "undefined") state_2 = "";
    value_187 = value_184.devicedata.capabilities;
    if (typeof value_187 == "undefined") value_187 = {};
    value_189 = value_184.devicedata.config;
    if (typeof config == "undefined") config = {};
    value_192 = "roomdevice.c4i";
    value_202 = value_184.itemdata.large_image;
    value_200 = value_184.itemdata.small_image;
    if (!value_202) value_202 = value_184.devicedata.large;
    if (!value_200) value_200 = value_184.devicedata.small;
    value_186 = {
      type: value_184.type,
      typeName: itemTypes[value_184.type],
      name: value_184.name,
      parentId: value_175,
      id: value_184.id,
      filename: value_192,
      proxy: "roomdevice",
      proxies: ["roomdevice"],
      proxyOrder: 1,
      siteId: value_171,
      siteName: value_172,
      buildingId: value_173,
      buildingName: value_174,
      floorId: value_175,
      floorName: value_176,
      roomId: value_184.id,
      roomName: value_184.name,
      roomHidden: value_178,
      tempHidden: value_206,
      largeImage: value_202,
      smallImage: value_200,
      protocolId: value_184.id,
      protocolName: value_184.name,
      protocolFilename: value_192,
      state: state_2,
      capabilities: value_187,
      config: value_189,
      bindingTypes: items_13
    };
    return value_186;
  } else if (value_184.type == 6) {
    value_192 = value_184.itemdata.config_data_file;
    value_203 = getProxiesCategories(items_10, value_191);
    value_186 = {
      type: value_184.type,
      typeName: itemTypes[value_184.type],
      name: value_184.name,
      parentId: value_183,
      id: value_184.id,
      state: state_2,
      proxy: value_198,
      proxies: items_10,
      proxyMeta: items_11,
      categories: value_203,
      siteId: value_171,
      siteName: value_172,
      buildingId: value_173,
      buildingName: value_174,
      floorId: value_175,
      floorName: value_176,
      roomId: value_177,
      roomName: value_179,
      roomHidden: value_178,
      filename: value_192,
      config: value_189,
      events: value_195,
      bindingTypes: items_13,
      protocolId: value_184.id,
      control: value_191,
      version: value_180,
      created: value_181,
      modified: value_182,
      model: value_193,
      manufacturer: value_194
    };
    return value_186;
  } else if (itemTypes[value_184.type] == "floor") {
    value_186 = {
      type: value_184.type,
      typeName: itemTypes[value_184.type],
      name: value_184.name,
      parentId: value_183,
      id: value_184.id,
      siteId: value_171,
      siteName: value_172,
      buildingId: value_173,
      buildingName: value_174,
      floorId: value_184.id,
      floorName: value_184.name,
      largeImage: value_184.itemdata.large_image,
      smallImage: value_184.itemdata.small_image
    };
    return value_186;
  } else if (itemTypes[value_184.type] == "building") {
    value_186 = {
      type: value_184.type,
      typeName: itemTypes[value_184.type],
      name: value_184.name,
      parentId: value_183,
      id: value_184.id,
      siteId: value_171,
      siteName: value_172,
      buildingId: value_184.id,
      buildingName: value_184.name,
      largeImage: value_184.itemdata.large_image,
      smallImage: value_184.itemdata.small_image
    };
    return value_186;
  } else if (itemTypes[value_184.type] == "site") {
    value_186 = {
      type: value_184.type,
      typeName: itemTypes[value_184.type],
      name: value_184.name,
      parentId: 1,
      id: value_184.id,
      siteId: value_184.id,
      siteName: value_184.name,
      largeImage: value_184.itemdata.large_image,
      smallImage: value_184.itemdata.small_image
    };
    return value_186;
  } else if (value_184.type == 9) {
    if (value_184.devicedata) value_191 = value_184.devicedata.control;
    value_186 = {
      type: value_184.type,
      typeName: itemTypes[value_184.type],
      control: value_191,
      name: value_184.name,
      id: value_184.id,
      proxy: value_198,
      proxies: items_10,
      config: value_189,
      parentId: 1
    };
    return value_186;
  } else if (value_184.type == 1) {
    value_186 = {
      type: value_184.type,
      typeName: itemTypes[value_184.type],
      name: value_184.name,
      id: value_184.id,
      parentId: 1,
      control: itemTypes[value_184.type] + "device"
    };
    return value_186;
  }
};
var getItem;
exports.getItem = getItem = function (arg1_129, arg2_49) {
  exports.sendCommand("GetItem", {
    iditem: arg1_129,
    filter: 0
  }, false, function (arg1_130, arg2_50) {
    if (arg1_130) {
      logger.warn("Error getting item:", arg1_129, arg1_130);
      arg2_49({});
      return;
    }
    var item_4 = rh.parser.toJson(arg2_50, {
      sanitize: false,
      object: true,
      coerce: true,
      excludeTags: rh.ItemExcludeTags
    }).c4soap.item;
    if (!item_4) {
      logger.warn("Empty getItem:", arg1_129, arg2_50);
      arg2_49({});
      return;
    }
    arg2_49(item_4);
    logger.info("got item ", arg1_129);
  });
};
exports.getProjectItem = function (arg1_131) {
  var value_207 = 1;
  exports.sendCommand("GetItem", {
    iditem: value_207,
    filter: 0
  }, false, function (arg1_132, arg2_51) {
    if (arg1_132) {
      logger.warn("Error getting item:", value_207, arg1_132);
      arg1_131({});
      return;
    }
    var item_5 = rh.parser.toJson(arg2_51, {
      sanitize: false,
      object: true,
      coerce: true,
      coerceexcepttags: ["top_on", "top_off", "bottom_on", "bottom_off", "toggle_on", "toggle_off", "backlight"],
      excludeTags: rh.ItemExcludeTags
    }).c4soap.item;
    if (!item_5) {
      logger.warn("Empty getItem:", value_207, arg2_51);
      arg1_131({});
      return;
    }
    parseProjectItem(item_5);
    logger.info("Got Project Item.");
    if (arg1_131) arg1_131();
  });
};
exports.getInitialProjectVersion = function () {
  return new Promise(function (resolve_5, reject_5) {
    exports.getProjectItem(function (arg1_133) {
      if (arg1_133) reject_5(arg1_133);
      resolve_5(exports.ProjectVersion);
    });
  });
};
function applyChildren(arg1_134, arg2_52) {
  var value_208 = exports.ItemTableIndexedByDevice[arg1_134];
  var items_14 = [];
  var length_4 = exports.ItemTable.length;
  for (let value_209 = 0; value_209 < length_4; value_209++) {
    if (exports.ItemTable[value_209].parentId == arg1_134) items_14.push(exports.ItemTable[value_209]);
  }
  for (let value_210 = 0; value_210 < items_14.length; value_210++) {
    let value_211 = items_14[value_210];
    arg2_52(value_208, value_211);
    applyChildren(value_211.id, arg2_52);
  }
}
function buildTree(arg1_135) {
  var items_15 = [];
  var length_5 = exports.ItemTable.length;
  for (var value_212 = 0; value_212 < length_5; value_212++) {
    if (exports.ItemTable[value_212].id != arg1_135 && exports.ItemTable[value_212].parentId == arg1_135) items_15.push({
      id: exports.ItemTable[value_212].id
    });
  }
  for (value_212 = 0; value_212 < items_15.length; value_212++) {
    var value_213 = items_15[value_212];
    value_213.children = buildTree(value_213.id);
  }
  return items_15;
}
function lastChild(arg1_136) {
  if (arg1_136.children.length > 0) return lastChild(arg1_136.children[arg1_136.children.length - 1]); else return arg1_136.id;
}
function findLastChildofId(arg1_137, arg2_53) {
  var value_214 = lastChild({
    id: arg1_137,
    children: arg2_53
  });
  return value_214;
}
var removedDevices = {};
var itemChangedQueueReinserted = {};
var itemChangedQueue = async.priorityQueue(function (arg1_138, arg2_54) {
  var value_215 = setTimeout(function () {
    callback_13 = function () {};
    logger.error("Timeout calling itemChangedQueue Update for ", arg1_138, " exiting Broker and letting Sysman restart us.");
    process.exit();
  }, 120000);
  var callback_13 = function () {
    clearTimeout(value_215);
    arg2_54();
  };
  ProcessEventQueueItem(arg1_138, callback_13);
}, 1);
function ProcessEventQueueItem(arg1_139, arg2_55) {
  if (exports.DirectorStatus == "noclients") {
    logger.info("Got event after clients disconnected.  Discarding.");
    return;
  }
  if (arg1_139.evtName == "OnItemAdded") {
    var iditem_2 = arg1_139.iditem;
    var value_216;
    if (removedDevices[iditem_2] || removedDevices[arg1_139.idparent]) {
      if (iditem_2 >= 100000) {
        delete removedDevices[iditem_2];
        logger.warn("Adding special device back to the project.");
      } else {
        logger.warn("OnItemAdded from previously removed device.  Ignoring.", iditem_2);
        arg2_55();
        return;
      }
    }
    if (arg1_139.itemtype == 8) {
      exports.RoomList.push(iditem_2);
    }
    if (arg1_139.idparent) value_216 = exports.ItemTableIndexedByDevice[arg1_139.idparent];
    logger.info("Adding item ", arg1_139.iditem);
    stats.increment("directorOnItemAdded");
    if (arg1_139.itemtype == 7 && !value_216) {
      stats.increment("outoforderOnItemAdded");
      logger.info("out of order OnItemAdded; reinserting into queue.");
      if (!itemChangedQueueReinserted[arg1_139.iditem]) itemChangedQueueReinserted[arg1_139.iditem] = 1; else itemChangedQueueReinserted[arg1_139.iditem] = itemChangedQueueReinserted[arg1_139.iditem] + 1;
      if (itemChangedQueueReinserted[arg1_139.iditem] < 20) {
        setImmediate(function () {
          itemChangedQueue.push(arg1_139, 1);
          arg2_55();
        });
        return;
      } else {
        logger.error("Broker was unable to recover from the out-of-order onItemAdded message.  Exiting broker and allowing sysman to restart it.  Item details: " + JSON.stringify(arg1_139));
        process.exit();
      }
    } else {
      if (itemChangedQueueReinserted[arg1_139.iditem]) delete itemChangedQueueReinserted[arg1_139.iditem];
    }
    let value_220 = 0;
    function helper_6() {
      getItem(arg1_139.iditem, function (arg1_140) {
        var value_221 = getItemTableEntry(arg1_140, arg1_139.idparent);
        if (value_221) {
          logger.debug("before insert");
          exports.Items.insert(value_221);
          logger.debug("after insert");
          networkBindingManager.getNetworkBindingsByDevice(arg1_140.id).then(function () {
            return bindingManager.cacheItemBindings(arg1_140.id);
          }).then(function () {
            emitEvent("bOnItemAdded", arg1_139);
            clearTimeout(eventQueuePauseTID);
            eventQueue.resume();
            performance.mark("itemadded-end");
            performance.measure("additem", "itemadded-begin", "itemadded-end");
            arg2_55();
          });
        } else {
          if (value_220 < 5) {
            logger.warn("Retrying getItem for ", arg1_139.iditem);
            value_220++;
            setTimeout(helper_6, 500);
          } else {
            logger.error("Unable to get itemTableEntry for ", arg1_139.iditem);
            arg2_55();
          }
        }
      });
    }
    helper_6();
    return;
  }
  var iditem_3 = arg1_139.iditem;
  if (!iditem_3) iditem_3 = arg1_139.iddevice;
  var value_217 = exports.ItemTableIndexedByDevice[iditem_3];
  if (!value_217 && iditem_3 != 1) {
    logger.info("Ignoring event for item not yet added or previously removed.");
    arg2_55();
    return;
  } else if (arg1_139.evtName == "OnItemDataChanged" || arg1_139.evtName == "OnDeviceDataChanged") {
    stats.increment(arg1_139.evtName + "." + iditem_3);
    throttledOnEvent({
      index: arg1_139.evtName + ":" + iditem_3,
      throttleDelay: 1500,
      drainCallback: function () {
        stats.increment("throttledDeviceDataChanged." + arg1_139.evtName + "." + iditem_3);
        let value_222 = exports.ItemTableIndexedByDevice[arg1_139.iditem];
        if (typeof value_222 == "undefined") {
          return;
        }
        var items_17 = [];
        if (value_222 && value_222.type == 6) {
          if (arg1_139.evtName == "OnDeviceDataChanged") items_17 = _.map(sift({
            parentId: arg1_139.iditem
          }, exports.ItemTable), "id");
        }
        items_17.push(arg1_139.iditem);
        Promise.each(items_17, function (arg1_141) {
          return new Promise(function (resolve_6, reject_6) {
            if (arg1_141 == 1) {
              logger.info("Parsing project item.");
              exports.getProjectItem(function () {
                resolve_6();
              });
              return;
            }
            getItem(arg1_141, function (arg1_142) {
              var value_223 = exports.ItemTableIndexedByDevice[arg1_141];
              if (Object.keys(arg1_142).length == 0) {
                logger.warn("Item was deleted.  Discarding event:", JSON.stringify(arg1_139));
                resolve_6();
                return;
              }
              var value_224 = getItemTableEntry(arg1_142, value_223.parentId);
              if (value_224) {
                if (value_217.capabilities && value_217.capabilities.UI) {
                  delete value_217.capabilities.UI;
                }
                logger.debug("On Item/Device DataChanged: checking item ", value_223.id);
                var value_225 = exports.ItemTableIndexedByDevice[arg1_141];
                exports.ItemTableIndexedByDevice[arg1_141] = value_224;
                var value_226 = exports.ItemTable.indexOf(value_223);
                if (value_226 != -1) exports.ItemTable.splice(value_226, 1, value_224);
                if (value_225.deviceOrder) value_224.deviceOrder = value_225.deviceOrder;
                if (value_225.roomOrder) value_224.roomOrder = value_225.roomOrder;
                if (value_225.proxyOrder) value_224.proxyOrder = value_225.proxyOrder;
                if (value_225.floorOrder) value_224.floorOrder = value_225.floorOrder;
                if (value_225.siteOrder) value_224.siteOrder = value_225.siteOrder;
                if (value_225.buildingOrder) value_224.buildingOrder = value_225.buildingOrder;
                bindingManager.cacheItemBindings(value_223.id).then(function () {
                  if (value_222.type == 8) {
                    emitEvent("bRoomItemDataChanged", value_224);
                  }
                  emitEvent("bOnItemDataChanged", value_224);
                  resolve_6();
                });
              }
            });
          });
        }).then(function () {
          return networkBindingManager.cacheItemNetworkBindingsThrottled(iditem_3);
        });
      }
    });
    arg2_55();
    return;
  } else if (arg1_139.evtName == "OnItemMoved") {
    bindingManager.processBinding(arg1_139);
    var idnewparent_2 = arg1_139.idnewparent;
    iditem_2 = arg1_139.iditem;
    value_216 = exports.ItemTableIndexedByDevice[idnewparent_2];
    var value_218 = 0;
    var items_16 = [];
    function helper_7(arg1_143, arg2_56) {
      exports.ItemTable.splice(exports.ItemTable.indexOf(arg2_56), 1);
      items_16.push(arg2_56);
      if (arg1_143) {
        if (arg1_143.siteId) {
          arg2_56.siteId = arg1_143.siteId;
          arg2_56.siteName = arg1_143.siteName;
        }
        if (arg1_143.buildingId) {
          arg2_56.buildingId = arg1_143.buildingId;
          arg2_56.buildingName = arg1_143.buildingName;
        }
        if (arg1_143.floorId) {
          arg2_56.floorId = arg1_143.floorId;
          arg2_56.floorName = arg1_143.floorName;
        }
        if (arg1_143.roomId) {
          arg2_56.roomId = arg1_143.roomId;
          arg2_56.roomName = arg1_143.roomName;
        }
      }
    }
    value_217.parentId = idnewparent_2;
    helper_7(value_216, value_217);
    applyChildren(iditem_2, function (arg1_144, arg2_57) {
      logger.debug("updating child ", arg2_57.name, " of parent ", arg1_144.name);
      helper_7(arg1_144, arg2_57);
    });
    if (arg1_139.idbeforeitem != 0) {
      value_218 = exports.ItemTable.indexOf(exports.ItemTableIndexedByDevice[arg1_139.idbeforeitem]);
      logger.debug("Splice item in at ", value_218);
    } else {
      var value_219 = findLastChildofId(idnewparent_2, buildTree(idnewparent_2));
      if (value_219) {
        value_218 = exports.ItemTable.indexOf(exports.ItemTableIndexedByDevice[value_219]) + 1;
        logger.debug("Splice item in at ", value_218);
      } else {
        value_218 = exports.ItemTable.indexOf(exports.ItemTableIndexedByDevice[idnewparent_2]) + 1;
        logger.debug("Splice item into empty parent at ", value_218);
      }
    }
    rh.insertArrayAt(exports.ItemTable, value_218, items_16);
    exports.Items.updateDeviceOrder();
    arg2_55();
    return;
  } else if (arg1_139.evtName == "OnItemNameChanged") {
    bindingManager.processBinding(arg1_139);
    networkBindingManager.processNetworkBinding(arg1_139);
    if (arg1_139.iditem == 1) {
      getItem(arg1_139.iditem, function (arg1_145) {
        logger.debug("Reparsing project item.");
        parseProjectItem(arg1_145);
        exports.ItemTableIndexedByDevice[1].name = arg1_145.name;
        exports.Items.update(exports.ItemTableIndexedByDevice[1]);
        emitEvent("bItemRenamed", arg1_139);
        arg2_55();
      });
      return;
    } else {
      exports.renameItem(arg1_139.iditem, arg1_139.name);
      exports.Items.update(exports.ItemTableIndexedByDevice[arg1_139.iditem]);
      emitEvent("bItemRenamed", arg1_139);
      arg2_55();
      return;
    }
  } else if (arg1_139.evtName == "OnBindingEntryAdded") {
    bindingManager.processBinding(arg1_139);
    stats.increment(arg1_139.evtName + "." + iditem_3);
    throttledOnEvent({
      index: arg1_139.evtName + ":" + iditem_3,
      drainCallback: function () {
        emitEvent("bOnItemDataChanged", value_217);
      }
    });
    arg2_55();
    return;
  } else if (arg1_139.evtName == "OnBindingEntryRemoved" || arg1_139.evtName == "OnBindingEntryRenamed") {
    bindingManager.processBinding(arg1_139);
    stats.increment(arg1_139.evtName + "." + iditem_3);
    throttledOnEvent({
      index: arg1_139.evtName + ":" + iditem_3,
      drainCallback: function () {
        logger.info("Binding entry removed/renamed. Notify listeners that item changed.");
        emitEvent("bOnItemDataChanged", value_217);
      }
    });
    arg2_55();
    return;
  } else if (["OnNetworkBindingAdded", "OnNetworkBindingRegistered", "OnNetworkBindingUnregistered", "OnNetworkBindingRemoved", "OnNetworkBindingStatusChanged", "OnNetworkBindingAddressChanged"].indexOf(arg1_139.evtName) != -1) {
    networkBindingManager.processNetworkBinding(arg1_139);
    stats.increment(arg1_139.evtName + "." + iditem_3);
    if (arg1_139.evtName === "OnNetworkBindingRemoved" && arg1_139.iddevice === exports.directorId) {
      exports.directorId = 0;
      exports.updateZigbeeZservers();
      exports.updateDirectorInfo();
    }
    arg2_55();
    return;
  }
  logger.info("processing itemChangedQueue - event ignored.", arg1_139.evtName);
  arg2_55();
}
itemChangedQueue.drain = _.throttle(function () {
  logger.info("itemChangedQueue.drain.  emit bProjectParsedByBroker.  tasks:", JSON.stringify(itemChangedQueue.tasks));
  emitEvent("bProjectParsedByBroker", {});
}, 1000, {
  leading: false,
  trailing: true
});
var throttledOnEventQueue = {};
function throttledOnEvent(arg1_146) {
  var index_2 = arg1_146.index;
  var callback_14 = arg1_146.callback;
  var drainCallback_2 = arg1_146.drainCallback;
  var throttleDelay_2 = arg1_146.throttleDelay;
  if (!throttleDelay_2) throttleDelay_2 = 250;
  if (!throttledOnEventQueue[index_2]) {
    throttledOnEventQueue[index_2] = {
      tid: null,
      callbacks: []
    };
  } else {
    clearTimeout(throttledOnEventQueue[index_2].tid);
  }
  var value_227 = throttledOnEventQueue[index_2];
  value_227.index = index_2;
  if (callback_14) value_227.callbacks.push(callback_14);
  value_227.tid = setTimeout(function () {
    var value_227_2 = value_227;
    throttledOnEventQueue[index_2] = {
      tid: null,
      callbacks: []
    };
    for (var value_228 = 0; value_228 < value_227_2.callbacks.length; value_228++) {
      if (typeof (value_227_2.callbacks[value_228] == "function")) {
        value_227_2.callbacks[value_228]();
      }
    }
    if (typeof drainCallback_2 == "function") drainCallback_2();
    throttledOnEventQueue[index_2] = null;
    delete throttledOnEventQueue[index_2];
  }, throttleDelay_2);
}
exports.renameItem = function (arg1_147, nameArg) {
  var value_229 = exports.ItemTableIndexedByDevice[arg1_147];
  try {
    if (value_229.name != nameArg) {
      value_229.name = nameArg;
      if (value_229.id == value_229.protocolId) value_229.protocolName = nameArg;
      if (value_229.typeName == "room") value_229.roomName = nameArg;
      if (value_229.typeName == "building") value_229.buildingName = nameArg;
      if (value_229.typeName == "floor") value_229.floorName = nameArg;
      if (value_229.typeName == "site") value_229.siteName = nameArg;
      function helper_8(arg1_148, arg2_58) {
        let value_230 = false;
        if (arg1_148.siteId) {
          if (arg2_58.siteName != arg1_148.siteName) {
            arg2_58.siteName = arg1_148.siteName;
            value_230 = true;
          }
        }
        if (arg1_148.buildingId) {
          if (arg2_58.buildingName != arg1_148.buildingName) {
            arg2_58.buildingName = arg1_148.buildingName;
            value_230 = true;
          }
        }
        if (arg1_148.floorId) {
          if (arg2_58.floorName != arg1_148.floorName) {
            arg2_58.floorName = arg1_148.floorName;
            value_230 = true;
          }
        }
        if (arg1_148.roomId) {
          if (arg2_58.roomName != arg1_148.roomName) {
            arg2_58.roomName = arg1_148.roomName;
            value_230 = true;
          }
        }
        if (value_230) exports.Items.update(arg2_58);
      }
      if (value_229.type != 6 && value_229.type != 7) {
        applyChildren(value_229.id, function (arg1_149, arg2_59) {
          logger.debug("updating child ", arg2_59.name, " of parent ", arg1_149.name);
          helper_8(arg1_149, arg2_59);
        });
      }
      exports.Items.update(value_229);
    }
  } catch (error_9) {
    logger.error("Unable to change name for item ", arg1_147, ":", error_9.message);
  }
};
exports.onItemAdded = function (arg1_150) {
  itemChangedQueue.push(arg1_150, 1);
};
exports.on("OnSysmanResponse", arg1_151 => {
  if (arg1_151.response.match(/Enabled broker/)) {
    updateDirectorInfo(function () {
      logger.info("Director id is ", exports.directorId);
    });
  }
});
exports.onItemChanged = function (arg1_152) {
  itemChangedQueue.push(arg1_152, 2);
};
exports.onItemVariableChanged = function (arg1_153) {
  if (arg1_153.evtName == "OnVariableAdded" || arg1_153.evtName == "OnUserVariableAdded") {
    let value_232 = _.cloneDeep(arg1_153);
    if (!value_232.hasOwnProperty("hidden")) value_232.hidden = 0;
    value_232.variableid = value_232.idvariable;
    delete value_232.idvariable;
    value_232.deviceid = value_232.iddevice;
    delete value_232.iddevice;
    let value_233 = parseVariableObject(value_232);
    if (value_233.type == "XML" && value_233.value != "") {
      value_233.value = rh.parser.toJson(value_233.value, {
        sanitize: false,
        object: true
      });
    }
    delete value_233.evtName;
    var value_231 = value_233.id + ":" + value_233.variableId;
    value_233.varIndex = value_231;
    exports.VariablesTableIndexed[value_233.id + ":" + value_233.variableId] = value_233;
    exports.ItemHasVariables[value_233.id] = true;
    exports.VariablesTable.push(value_233);
    emitEvent("bVariableAdded", value_233);
  } else if (arg1_153.evtName == "OnVariableRemoved") {
    let value_234 = arg1_153.iddevice + ":" + arg1_153.idvariable;
    const value_235 = exports.VariablesTable.findIndex(arg1_154 => arg1_154.variableId == arg1_153.idvariable && arg1_154.id == arg1_153.iddevice);
    if (typeof value_235 != "undefined") exports.VariablesTable.splice(value_235, 1);
    delete exports.VariablesTableIndexed[value_234];
    delete exports.ItemHasVariables[arg1_153.iddevice];
    emitEvent("bVariableRemoved", arg1_153);
  } else if (arg1_153.evtName == "OnVariableRenamed") {
    let value_236 = arg1_153.iddevice + ":" + arg1_153.idvariable;
    let value_237 = exports.VariablesTableIndexed[value_236];
    value_237.varName = arg1_153.name;
    emitEvent("bVariableRenamed", value_237);
  }
};
exports.removeItem = function (arg1_155) {
  var iditem_4 = arg1_155.iditem;
  removedDevices[iditem_4] = true;
  logger.info("Removing device ", iditem_4);
  try {
    if (arg1_155.itemtype == 8) {
      exports.RoomList.splice(exports.RoomList.indexOf(arg1_155.iditem), 1);
    }
    bindingManager.processBinding(arg1_155);
    networkBindingManager.processNetworkBinding(arg1_155);
    exports.Items.remove(iditem_4);
    if (exports.directorId == iditem_4) {
      exports.directorId = 0;
      exports.updateZigbeeZservers();
      exports.updateDirectorInfo();
    } else {
      exports.Items.updateDeviceOrder();
      emitEvent("bProjectParsedByBroker", {
        id: iditem_4,
        status: "removed"
      });
    }
  } catch (error_10) {
    console.log("caught exception", error_10);
  }
};
var getProjectTimezone = function (arg1_156) {
  sendCommand("GetTimezone", {}, false, function (arg1_157, arg2_60) {
    var value_238 = rh.parser.toJson(arg2_60, {
      object: true
    });
    value_238 = value_238.c4soap;
    arg1_156(value_238.$t);
  });
};
var getProjectLocale = function (arg1_158) {
  sendCommand("GetLocale", {}, false, function (arg1_159, arg2_61) {
    var value_239 = rh.parser.toJson(arg2_61, {
      object: true
    });
    value_239 = value_239.c4soap.locale_info;
    if (value_239.locale == "C") value_239.locale = "en-us";
    if (value_239.secondary_locale == "C") value_239.secondary_locale = "en-us";
    arg1_158(value_239);
  });
};
var DirectorLocales = [];
exports.getLocales = function (arg1_160, arg2_62) {
  var sysman = require("./sysman");
  if (DirectorLocales.length > 0) {
    arg1_160(DirectorLocales);
    return;
  }
  sysman.Request("locales", function (arg1_161, arg2_63) {
    let value_240 = rh.parseXML(arg2_63);
    if (value_240 && value_240.LanguagePackages) {
      value_240 = value_240.LanguagePackages.LanguagePackage;
      arg1_160(value_240);
    } else {
      arg2_62(new Error("Unable to retrieve locales from sysman. " + JSON.stringify(arg1_161)));
    }
  });
};
router.get("/api/v1/discovered_devices/html", rh.requireAuth("/director-readonly"), function (req_9, res_8) {
  res_8.locals.query = req_9.query;
  res_8.render("discoveredDevices", {
    title: "Discovered Devices",
    open: "<*",
    close: "*>",
    data: exports.localDrivers
  });
});
var openModeTimerID = null;
function allowZigbeeOpenModeJoin(arg1_162) {
  if (openModeTimerID != null) {
    clearTimeout(openModeTimerID);
  }
  var DeviceZServersTable_2 = exports.DeviceZServersTable;
  if (typeof arg1_162 != "undefined") {
    if (exports.DeviceZServersTable.indexOf(arg1_162) != -1) {
      DeviceZServersTable_2 = [arg1_162];
    } else {
      logger.warn("Attempting to open zigbee mesh on a device that is not in the zservers table", arg1_162, JSON.stringify(exports.DeviceZServersTable));
      return;
    }
  }
  _.each(DeviceZServersTable_2, function (arg1_163) {
    logger.info("Allow open_mode zigbee join on  ", arg1_163);
    exports.sendCommand("AllowZigbeeJoin", {
      iddevice: arg1_163,
      timeout: 254,
      open_mode: "True"
    }, false, function (arg1_164, arg2_64) {});
  });
  openModeTimerID = setTimeout(function () {
    allowZigbeeOpenModeJoin(arg1_162);
  }, 250 * 1000);
}
function closeZigbeeOpenModeJoin(arg1_165) {
  if (openModeTimerID != null) {
    clearTimeout(openModeTimerID);
  }
  var DeviceZServersTable_3 = exports.DeviceZServersTable;
  if (typeof arg1_165 != "undefined") {
    if (exports.DeviceZServersTable.indexOf(arg1_165) != -1) {
      DeviceZServersTable_3 = [arg1_165];
    } else {
      logger.warn("Attempting to open zigbee mesh on a device that is not in the zservers table", arg1_165);
      return;
    }
  }
  logger.info("Closing zigbee open mode ", JSON.stringify(DeviceZServersTable_3));
  _.each(DeviceZServersTable_3, function (arg1_166) {
    exports.sendCommand("AllowZigbeeJoin", {
      iddevice: arg1_166,
      timeout: 0,
      open_mode: "False"
    }, false, function (arg1_167, arg2_65) {});
  });
}
var zwaveopenModeTimerID = null;
function allowZwaveOpenModeJoin() {
  if (zwaveopenModeTimerID != null) {
    clearTimeout(zwaveopenModeTimerID);
  }
  var zwaveConvenience = require("./zwaveConvenience.js");
  zwaveConvenience.getControllerStatus().then(function () {
    zwaveConvenience.zwaveCliCmd(zwaveConvenience.selectedServer, "add node abort");
  }).then(function () {
    return zwaveConvenience.zwaveCliCmd(zwaveConvenience.selectedServer, "add node");
  });
  zwaveopenModeTimerID = setTimeout(function () {
    allowZwaveOpenModeJoin();
  }, 55 * 1000);
}
function closeZwaveOpenModeJoin() {
  var zwaveConvenience_2 = require("./zwaveConvenience.js");
  if (zwaveopenModeTimerID != null) {
    clearTimeout(openModeTimerID);
  }
  zwaveConvenience_2.getControllerStatus().then(function () {
    zwaveConvenience_2.zwaveCliCmd(zwaveConvenience_2.selectedServer, "add node abort");
  });
}
function discoveredDevices(req_10, res_9, arg3_14, arg4_7) {
  var value_241 = {};
  var value_242 = rh.stringToBoolean(req_10.query.NOTADDED);
  var fl_2 = req_10.locals.fl;
  var value_243 = {};
  if (req_10.query.hasOwnProperty("FILTER")) fl_2 = req_10.query.FILTER.split(/,/);
  var items_18 = [];
  if (req_10.query.hasOwnProperty("PROTOCOL")) items_18 = req_10.query.PROTOCOL.toLowerCase().split(/,/);
  if (arg3_14 && items_18.length == 0) {
    if (exports.DeviceZServersTable.indexOf(arg3_14) != -1) {
      items_18.push("zigbee");
    }
    if (exports.directorId == arg3_14) {
      items_18.push("sddp");
    }
    if (typeof ItemTableIndexedByDevice[100123] != "undefined") {
      items_18.push("zwave");
    }
  }
  if (items_18.length == 0) items_18 = undefined;
  if (!items_18 || items_18.indexOf("zigbee") != -1 && openModeTimerID != null) {
    clearTimeout(openModeTimerID);
  }
  if (!items_18 || items_18.indexOf("zwave") != -1 && zwaveopenModeTimerID != null) {
    clearTimeout(zwaveopenModeTimerID);
  }
  Promise.resolve().then(function () {
    var callback_15 = function (arg1_168) {
      var items_19 = [];
      _.each(arg1_168, function (arg1_169) {
        if (arg1_169.hasOwnProperty("c4i")) {
          arg1_169.filename = arg1_169.c4i;
          arg1_169.c4i = undefined;
          delete arg1_169.c4i;
        }
        if (arg1_169.hasOwnProperty("devicetype")) {
          arg1_169.searchType = arg1_169.devicetype;
          arg1_169.devicetype = undefined;
          delete arg1_169.devicetype;
        }
        if (arg1_169.hasOwnProperty("addresstype")) {
          arg1_169.addressType = arg1_169.addresstype;
          arg1_169.addresstype = undefined;
          delete arg1_169.addresstype;
        }
        if (arg1_169.hasOwnProperty("primary_proxy")) {
          arg1_169.primaryProxy = arg1_169.primary_proxy;
          arg1_169.primary_proxy = undefined;
          delete arg1_169.primary_proxy;
        }
        var value_245 = networkBindingManager.idForUUIDInProject(arg1_169.uuid);
        arg1_169.protocolId = value_245;
        var value_246 = false;
        if (value_242 == true && (arg1_169.protocolId === undefined || arg1_169.protocolId == 0) && arg1_169.addressType != 3 || value_242 == false) {
          value_246 = true;
        }
        if (arg1_169.searchType == 0 && arg1_169.addressType == 3) {
          arg1_169.searchType = "This is a zigbee zombie - plz restart director.";
        }
        if (items_18) {
          if (value_246) {
            var value_247 = false;
            if (arg1_169.addressType == 8 && items_18.indexOf("zwave") != -1) value_247 = true;
            if (arg1_169.addressType == 3 && items_18.indexOf("zigbee") != -1) value_247 = true;
            if (arg1_169.sddp == true && items_18.indexOf("sddp") != -1) value_247 = true;
            if (value_247 == false) value_246 = false;
          }
        }
        value_243[arg1_169.uuid] = arg1_169;
        if (value_246) {
          items_19.push(arg1_169);
        }
      });
      return items_19;
    };
    function helper_9(arg1_170) {
      var value_248 = {};
      async.series([function (arg1_171) {
        exports.sendCommand("GetPhysicalDevices", {}, false, function (arg1_172, arg2_66) {
          var physicaldevices_2 = rh.parser.toJson(arg2_66, {
            sanitize: false,
            object: true
          }).c4soap.physicaldevices;
          logger.info("PhysicalDevices: ", physicaldevices_2);
          logger.info("Get Physical Devices.");
          if (physicaldevices_2) {
            var value_249 = callback_15(physicaldevices_2.physicaldevice);
            _.each(value_249, function (arg1_173) {
              if (arg1_173.addressType == rh.AddressType.AT_ZIGBEE) {
                value_248[arg1_173.uuid] = arg1_173;
              }
              arg1_173.searchType = arg1_173.devicetype;
              delete arg1_173.devicetype;
              arg1_173.configURL = arg1_173["config-url"];
              delete arg1_173["config-url"];
            });
          }
          arg1_171();
        });
      }, function (arg1_174) {
        exports.sendCommand("GetDiscoveredDevices", {}, false, function (arg1_175, arg2_67) {
          var discovered_2 = rh.parser.toJson(arg2_67, {
            sanitize: false,
            object: true
          }).c4soap.discovered;
          var value_250 = (discovered_2.sddpdevices || ({})).sddpdevice || [];
          if (!Array.isArray(value_250)) {
            value_250 = [value_250];
          }
          var value_251 = (discovered_2.zwavedevices || ({})).zwave || [];
          if (!Array.isArray(value_251)) {
            value_251 = [value_251];
          }
          _.each(value_250, function (arg1_176) {
            let value_252 = false;
            if (value_242 == true && (arg1_176.deviceid === undefined || arg1_176.deviceid == 0) && arg1_176.addressType != 3 || value_242 == false) {
              value_252 = true;
            }
            let value_253 = true;
            if (Array.isArray(items_18) && items_18.indexOf("sddp") == -1) value_253 = false;
            if (value_252 && value_253) {
              value_248[arg1_176.uuid] = arg1_176;
              arg1_176.addressType = rh.AddressType.AT_UUID;
              arg1_176.sddp = true;
              arg1_176.protocolId = arg1_176.deviceid;
              delete arg1_176.deviceid;
              arg1_176.primaryProxy = arg1_176.primary_proxy;
              delete arg1_176.primary_proxy;
              arg1_176.searchType = arg1_176.devicetype;
              delete arg1_176.devicetype;
              arg1_176.configURL = arg1_176["config-url"];
              delete arg1_176["config-url"];
            }
          });
          _.each(value_251, function (arg1_177) {
            let value_254 = false;
            if (value_242 == true && (arg1_177.deviceid === undefined || arg1_177.deviceid == 0) || value_242 == false) {
              value_254 = true;
            }
            let value_255 = true;
            if (Array.isArray(items_18) && items_18.indexOf("zwave") == -1) value_255 = false;
            if (value_254 && value_255) {
              value_248[arg1_177.uuid] = arg1_177;
              arg1_177.addressType = arg1_177.addresstype;
              delete arg1_177.addresstype;
              arg1_177.searchType = arg1_177.type;
              delete arg1_177.type;
              arg1_177.protocolId = arg1_177.deviceid;
              delete arg1_177.deviceid;
              arg1_177.primaryProxy = arg1_177.primary_proxy;
              delete arg1_177.primary_proxy;
            }
          });
          logger.info("GetSDDPDevices: ", JSON.stringify(value_250));
          arg1_174();
        });
      }], function (arg1_178, arg2_68) {
        var value_256 = rh.compareObjects(value_241, value_248);
        logger.info("discovered_devices changes:");
        _.each(value_256, function (arg1_179) {
          logger.info("    " + arg1_179.compareStatus + " " + arg1_179.uuid);
        });
        value_241 = value_248;
        let items_20 = _.filter(rh.filterItem(value_256, fl_2), arg1_180 => {
          return !_.isEmpty(arg1_180);
        });
        arg1_170(items_20);
      });
    }
    var value_244 = null;
    var SUBSCRIPTIONCLIENT_4 = req_10.query.SUBSCRIPTIONCLIENT;
    if (SUBSCRIPTIONCLIENT_4) {
      value_244 = ev.addSubscription({
        route: req_10.path,
        url: req_10.originalUrl
      });
      var subscriptionId_4 = value_244.initSubscription(req_10);
      value_244.addEvent({
        OnSystemEvent: "OnDeviceIdentified"
      });
      value_244.addEvent("bProjectParsedByBroker");
      value_244.addEvent({
        OnSystemEvent: "OnPhysicalDeviceAdded"
      });
      value_244.addEvent({
        OnSystemEvent: "OnPhysicalDeviceRemoved"
      });
      if (!items_18 || items_18.indexOf("sddp") != -1) value_244.addEvent({
        OnSystemEvent: "OnSDDPDeviceDiscover"
      });
      value_244.addEvent({
        OnSystemEvent: "OnNetworkBindingAdded"
      });
      value_244.addEvent({
        OnSystemEvent: "OnNetworkBindingRegistered"
      });
      value_244.addEvent({
        OnSystemEvent: "OnNetworkBindingUnregistered"
      });
      value_244.addEvent({
        OnSystemEvent: "OnDevicePreIdentify"
      });
      var callback_16 = function () {
        throttledOnEvent({
          index: "discoveredDevices" + ":" + SUBSCRIPTIONCLIENT_4,
          callback: function () {},
          drainCallback: function () {
            logger.info("drain for disco events ", "discoveredDevices" + ":" + SUBSCRIPTIONCLIENT_4);
            helper_9(function (arg1_181) {
              if (arg1_181.length > 0) {
                logger.info("emitting: ", arg1_181);
                value_244.emitToClient(arg1_181);
              }
            });
          },
          throttleDelay: 1000
        });
      };
      value_244.on("OnSystemEvent", function (arg1_182) {
        if (arg1_182.evtName == "OnDeviceIdentified" && arg1_182.iddevice == 0 && arg1_182.idbinding == 0) {
          var value_257 = value_243[arg1_182.type];
          if (!value_257 || value_257 && value_257.sent != true && value_257.addressType == 3) {
            helper_9(function (arg1_183) {
              value_257 = value_243[arg1_182.type];
              if (value_257 && arg1_182.iddevice == 0 && !value_257.sent) {
                if (value_257.addressType == 3) {
                  logger.info("Adding ", arg1_182.type, " to zigbeeDevices.");
                  value_244.emitToClient({
                    Identified: value_257
                  });
                  value_257.sent = true;
                }
              }
              if (!items_18 || items_18.indexOf("zigbee") != -1) {
                allowZigbeeOpenModeJoin(arg3_14);
              }
              if (!items_18 || items_18.indexOf("zwave") != -1) {}
            });
          }
        } else {
          callback_16();
        }
      });
      value_244.on("bProjectParsedByBroker", function (arg1_184) {
        callback_16();
      });
      value_244.on("end", function () {
        if (!items_18 || items_18.indexOf("zigbee") != -1) {
          closeZigbeeOpenModeJoin(arg3_14);
        }
        if (!items_18 || items_18.indexOf("zwave") != -1) {}
      });
      value_244.on("start", function () {
        if (!items_18 || items_18.indexOf("zigbee") != -1) {
          allowZigbeeOpenModeJoin(arg3_14);
        }
        if (!items_18 || items_18.indexOf("zwave") != -1) {}
        callback_16();
      });
      value_244.init(SUBSCRIPTIONCLIENT_4);
      res_9.send({
        subscriptionId: subscriptionId_4
      });
    } else {
      helper_9(function (arg1_185) {
        logger.info("discodev filtered devs:", arg1_185);
        _.each(arg1_185, function (arg1_186) {
          arg1_186.compareStatus = undefined;
          delete arg1_186.compareStatus;
        });
        res_9.send(arg1_185);
      });
    }
  });
}
exports.subscribeSystemEvents = function (req_11, res_10, idDevMapArg, arg4_8) {
  var items_21 = [];
  var items_22 = [];
  if (req_11.query.hasOwnProperty("SYSTEMEVENTS")) items_21 = req_11.query.SYSTEMEVENTS.split(/,/);
  if (req_11.query.hasOwnProperty("EVENTS")) items_22 = req_11.query.EVENTS.split(/,/);
  var value_258 = true;
  if (req_11.query.hasOwnProperty("PARSEXML")) {
    value_258 = rh.stringToBoolean(req_11.query.PARSEXML);
  }
  var value_259 = false;
  if (req_11.query.BUNDLE) value_259 = true;
  if (items_21.length == 0) {
    if (!arg4_8) items_21 = req_11.locals.fl; else items_21 = arg4_8;
  }
  if (items_21.length == 0 && items_22.length == 0) items_21 = ["OnAll"];
  if (!idDevMapArg) {
    var ID_2 = req_11.query.ID;
    if (ID_2) {
      idDevMapArg = ID_2.split(",");
    } else idDevMapArg = ["any"];
    if (idDevMapArg[0] == "0") idDevMapArg[0] = "any";
  }
  var SUBSCRIPTIONCLIENT_5 = req_11.query.SUBSCRIPTIONCLIENT;
  if (SUBSCRIPTIONCLIENT_5) {
    var value_260 = null;
    value_260 = ev.addSubscription({
      route: req_11.baseUrl + req_11.path,
      url: req_11.originalUrl
    });
    var items_23 = [];
    var value_261 = _.throttle(function () {
      if (items_23.length > 0) {
        var items_23_2 = items_23;
        items_23 = [];
        if (value_258) {
          items_23_2 = rh.parseXMLinJSON(JSON.parse(JSON.stringify(items_23_2)));
        }
        value_260.emitToClient(items_23_2);
      }
    }, 200, {
      leading: true,
      trailing: true
    });
    var subscriptionId_5 = value_260.initSubscription(req_11);
    for (var value_262 = 0; value_262 < items_21.length; value_262++) {
      var value_263 = {
        OnSystemEvent: items_21[value_262]
      };
      if (idDevMapArg && idDevMapArg.length > 0) {
        value_263.idDevMap = idDevMapArg;
      }
      value_260.addEvent(value_263);
    }
    let callback_17 = function (eventArg) {
      value_260.addEvent(eventArg);
      value_260.on(eventArg, arg1_187 => {
        let value_265 = _.cloneDeep(arg1_187);
        value_265.event = eventArg;
        if (value_259) {
          items_23.push(value_265);
          value_261();
        } else {
          if (value_258) {
            value_265 = rh.parseXMLinJSON(JSON.parse(JSON.stringify(value_265)));
          }
          value_260.emitToClient(value_265);
        }
      });
    };
    for (let value_264 of items_22) {
      callback_17(value_264);
    }
    value_260.on("OnSystemEvent", function (arg1_188) {
      var value_266 = false;
      if (typeof idDevMapArg == "undefined") {
        value_266 = true;
      } else if (typeof idDevMapArg != "undefined" && idDevMapArg[0] == "any") {
        value_266 = true;
      } else {
        value_266 = _.includes(idDevMapArg, String(arg1_188.iddevice));
      }
      var value_267 = false;
      if (items_21[0] == "OnAll") value_267 = true; else value_267 = _.includes(items_21, arg1_188.evtName);
      if (value_266 && value_267 || value_267 && !arg1_188.hasOwnProperty("iddevice")) {
        if (value_259) {
          items_23.push(arg1_188);
          value_261();
        } else {
          if (value_258) {
            arg1_188 = rh.parseXMLinJSON(JSON.parse(JSON.stringify(arg1_188)));
          }
          value_260.emitToClient(arg1_188);
        }
      }
    });
    value_260.on("end", function () {});
    value_260.on("start", function () {
      value_260.emitToClient({
        status: "started"
      });
    });
    value_260.init(SUBSCRIPTIONCLIENT_5);
    res_10.send({
      subscriptionId: subscriptionId_5
    });
  } else {
    var items_24 = ["OnAlive", "OnProjectChanged", "OnProjectNew", "OnProjectLoaded", "OnPIP", "OnItemAdded", "OnItemNameChanged", "OnItemDataChanged", "OnDeviceDataChanged", "OnItemRemoved", "OnItemMoved", "OnDriverAdded", "OnDeviceIdentified", "OnBindingAdded", "OnBindingRemoved", "OnNetworkBindingAdded", "OnNetworkBindingRemoved", "OnNetworkBindingRegistered", "OnNetworkBindingUnregistered", "OnCodeItemAdded", "OnCodeItemRemoved", "OnCodeItemMoved", "OnMediaInfoAdded", "OnMediaInfoModified", "OnMediaRemovedFromDevice", "OnMediaDataRemoved", "OnSongAddedToPlaylist", "OnSongRemovedFromPlaylist", "OnPhysicalDeviceAdded", "OnPhysicalDeviceRemoved", "OnDataToUI", "OnAccessModeChanged", "OnVariableAdded", "OnUserVariableAdded", "OnVariableRemoved", "OnVariableRenamed", "OnVariableChanged", "OnVariableBindingAdded", "OnVariableBindingRemoved", "OnVariableBindingRenamed", "OnVariableAddedToBinding", "OnVariableRemovedFromBinding", "OnMediaDeviceAdded", "OnMediaDeviceRemoved", "OnProjectLocked", "OnProjectLeaveLock", "OnDeviceOnline", "OnDeviceOffline", "OnSearchTypeFound", "OnNetworkBindingStatusChanged", "OnNetworkBindingAddressChanged", "OnZipcodeChanged", "OnLatitudeChanged", "OnLongitudeChanged", "OnDeviceAlreadyIdentified", "OnControllerDisabled", "OnDeviceFirmwareChanged", "OnLocaleChanged", "OnZigbeeNodesChanged", "OnZigbeeZapsChanged", "OnZigbeeMeshChanged", "OnZigbeeZserverChanged", "OnMiniAppNodeAdded", "OnSysmanResponse", "OnTimezoneChanged", "OnMediaZoneAdded", "OnMediaZoneRemoved", "OnMediaZoneChanged", "OnMediaDeviceChanged", "OnProjectEnterLock", "OnDeviceIdentifiedNoLicense", "OnZigBeeStickPresent", "OnZigBeeStickRemoved", "OnZigbeeNodeUpdateStatus", "OnZigbeeNodeUpdateSucceeded", "OnZigbeeNodeUpdateFailed", "OnZigbeeNodeOnline", "OnZigbeeNodeOffline", "OnSDDPDeviceStatus", "OnSDDPDeviceDiscover", "OnAccountInfoUpdated", "OnAccountInfoUpdating", "OnBindingEntryAdded", "OnBindingEntryRemoved", "OnControllerDisabled"];
    if (!arg4_8) res_10.send(items_24); else {
      res_10.send({});
    }
  }
};
exports.checkDeviceId = function (req_12, arg2_69, arg3_15) {
  var value_268;
  if (!req_12.locals) req_12.locals = {};
  if (req_12.locals && req_12.locals.deviceId) value_268 = req_12.locals.deviceId;
  if (!value_268) value_268 = Number(req_12.params.id);
  if (req_12.query.hasOwnProperty("FILTER")) req_12.locals.fl = req_12.query.FILTER.split(/,/);
  req_12.locals.deviceId = value_268;
  if (!Number.isNaN(Number(value_268))) {
    value_268 = Number(value_268);
    var value_269 = null;
    value_269 = exports.ItemTableIndexedByDevice[value_268];
    if (!value_269) {
      arg2_69.status(404).send({
        error: "item not found"
      });
      return;
    }
    req_12.locals.projItem = value_269;
  } else {
    arg2_69.status(404).send({
      error: "item not found. Not a numerical id."
    });
    return;
  }
  arg3_15();
};
router.get("/api/v1/system_events", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_13, res_11) {
  exports.subscribeSystemEvents(req_13, res_11);
});
router.get("/api/v1/system_events/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
router.get("/api/v1/discovered_devices", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_14, res_12) {
  discoveredDevices(req_14, res_12);
});
router.get("/api/v1/discovered_devices/:id([0-9]+)", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_15, res_13) {
  discoveredDevices(req_15, res_13, Number(req_15.params.id));
});
