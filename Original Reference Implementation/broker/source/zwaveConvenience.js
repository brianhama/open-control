// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var http = require("http");
var Promise = require("bluebird");
var queueAndThrottle = require("./queueAndThrottle.js");
var sift = require("sift");
var fs = require("fs");
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var updateService = null;
var dsdc = null;
var zwaveAgentID = 100123;
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  if (!dsdc) dsdc = director.sendDeviceCommandPromise;
  addRoutes();
  return router;
};
exports.selectedServer;
function addRoutes() {
  function helper(arg1, arg2) {
    var derefValue = rh.getDerefValue("data.zwave.controllers.controller", arg1);
    var items = [];
    var value_2 = false;
    if (arg1.data.zwave.result == "busy") {
      return {
        result: arg1.data.zwave.result
      };
    }
    _.each(derefValue, function (arg1_2) {
      if (arg1_2.status != 0) {
        if (arg1_2.selected) {
          exports.selectedServer = arg1_2.deviceid;
        }
        if (typeof arg2 == "undefined") {
          items.push(arg1_2);
          value_2 = true;
        } else if (arg1_2.deviceid == Number(arg2)) {
          items.push(arg1_2);
          value_2 = true;
        }
      }
    });
    if (!value_2) throw new Error("zwave controller id " + arg2 + " does not exist");
    return items;
  }
  exports.getControllerStatus = function () {
    var value_3 = false;
    return new Promise(function (resolve_2, reject) {
      var value_4 = director.onDataToUIWithTimeout(100123, function (arg1_3) {
        if (arg1_3.iddevice != 100123) return;
        value_3 = true;
        if (arg1_3.data && arg1_3.data.zwave && arg1_3.data.zwave.command == "GET_CONTROLLER_STATUS" && arg1_3.data.zwave.role == "response") {
          value_4({
            clear: true,
            removeListener: true
          });
          resolve_2(arg1_3);
        }
      }, function (arg1_4) {
        reject(arg1_4);
      }, 10000);
      setTimeout(function () {
        if (value_3) {
          return;
        } else {
          value_4({
            clear: true,
            removeListener: true
          });
          reject(new Error("Unable to communicate with zwave agent."));
        }
      }, 2000);
      dsdc(zwaveAgentID, "GET_CONTROLLER_STATUS", {}).catch(function (error_2) {
        reject(error_2);
      });
    });
  };
  exports.resetDefaults = function () {
    return new Promise(function (resolve_3, reject_2) {
      var value_5 = director.onDataToUIWithTimeout(100123, function (arg1_5) {
        if (arg1_5.iddevice != 100123) return;
        if (arg1_5.data && arg1_5.data.zwave && arg1_5.data.zwave.command == "RESET_DEFAULTS") {
          value_5({
            clear: true,
            removeListener: true
          });
          resolve_3(arg1_5.data.zwave);
        }
      }, function (arg1_6) {
        reject_2(arg1_6);
      }, 10000);
      return dsdc(zwaveAgentID, "RESET_DEFAULTS", {});
    });
  };
  exports.getNVMstream = function (arg1_7) {
    return new Promise(function (resolve_4, reject_3) {
      var value_6 = false;
      var value_7 = director.onDataToUIWithTimeout(100123, function (arg1_8) {
        if (arg1_8.iddevice != 100123) return;
        value_6 = true;
        if (arg1_8.data && arg1_8.data.zwave && arg1_8.data.zwave.command == "MANAGE_NVM") {
          if (arg1_8.data.zwave.result == "noSelectedController") {
            value_7({
              clear: true,
              removeListener: true
            });
            return reject_3(new Error("Zwave not enabled"));
          }
        }
        if (arg1_8.data && arg1_8.data.zwave && arg1_8.data.zwave.command == "ManageNvmMsg") {
          if (arg1_8.data.zwave.operation == "save") {
            if (arg1_7 && typeof arg1_7 == "function") {
              arg1_7(arg1_8.data.zwave.percent_complete);
            }
            if (arg1_8.data.zwave.result == "success") {
              if (arg1_8.data.zwave.percent_complete == 100) {
                value_7({
                  clear: true,
                  removeListener: true
                });
                if (process.platform == "darwin") {
                  var value_9 = "ssh";
                  resolve_4(value.spawn(value_9, ["root@" + config.get("ip"), "cat /etc/zwaved/nvm.json"], {
                    stdio: ["pipe", "pipe", "ignore"]
                  }).stdout);
                } else {
                  resolve_4(fs.createReadStream("/etc/zwaved/nvm.json"));
                }
              } else return;
            }
            if (arg1_8.data.zwave.result == "busy" || arg1_8.data.zwave.result == "inProgress") {
              return;
            } else {
              value_7({
                clear: true,
                removeListener: true
              });
              reject_3(new Error(arg1_8.data.zwave.result));
            }
          }
        }
      }, function (arg1_9) {
        reject_3(arg1_9);
      }, 60000);
      var value_8 = director.ItemTableIndexedByDevice[100123];
      if (value_8) {
        setTimeout(function () {
          if (value_6) {
            return;
          } else {
            value_7({
              clear: true,
              removeListener: true
            });
            reject_3(new Error("Unable to communicate with zwave agent."));
          }
        }, 2000);
        dsdc(zwaveAgentID, "MANAGE_NVM", {
          operation: "save"
        });
      } else reject_3(new Error("No Zwave Agent present"));
    });
  };
  exports.selectController = function (arg1_10, arg2_2) {
    return new Promise(function (resolve_5, reject_4) {
      var value_10 = director.onDataToUIWithTimeout(100123, function (arg1_11) {
        if (arg1_11.iddevice != 100123) return;
        if (arg1_11.data && arg1_11.data.zwave && arg1_11.data.zwave.command == "SELECT_CONTROLLER") {
          value_10({
            clear: true,
            removeListener: true
          });
          if (arg1_11.data.zwave.result == "success") {
            resolve_5(arg1_11.data.zwave);
          } else {
            reject_4(new Error(arg1_11.data.zwave.result));
          }
        }
      }, function (arg1_12) {
        reject_4(arg1_12);
      }, 10000);
      return dsdc(zwaveAgentID, "SELECT_CONTROLLER", {
        deviceid: arg1_10,
        operation: arg2_2 ? "select" : "deselect"
      });
    });
  };
  exports.getZwaveServers = function () {
    var value_11 = sift({
      "capabilities.supports_zwave": "true"
    }, director.ItemsTable);
    return Promise.resolve(value_11);
  };
  exports.listenForZwaveMessage = function (arg1_13, arg2_3) {
    arg1_13.addEvent({
      kind: "OnDataToUI",
      id: zwaveAgentID
    });
    arg1_13.on("OnDataToUI", function (arg1_14) {
      var value_12 = rh.getDerefValue("data.zwave", arg1_14) || ({});
      arg2_3(value_12);
    });
  };
  function helper_2(req, res, arg3) {
    var value_13 = null;
    var SUBSCRIPTIONCLIENT_2 = req.query.SUBSCRIPTIONCLIENT;
    var value_14 = director.ItemTableIndexedByDevice[zwaveAgentID];
    if (!value_14) {
      res.status(404).send({
        error: "Zwave Agent not found."
      });
      return;
    }
    if (SUBSCRIPTIONCLIENT_2) {
      value_13 = ev.addSubscription({
        route: req.path,
        url: req.originalUrl
      });
      var subscriptionId_2 = value_13.initSubscription(req);
      value_13.addEvent({
        kind: "OnDataToUI",
        id: zwaveAgentID
      });
      value_13.on("OnDataToUI", function (arg1_15) {
        var value_15 = rh.getDerefValue("data.zwave", arg1_15) || ({});
        if (value_15.command == "DaemonStatusMsg" || value_15.command == "SELECT_CONTROLLER") exports.getControllerStatus();
        if (value_15.command == "GetControllerStatus") value_13.emitToClient(helper(arg1_15, arg3)); else value_13.emitToClient(arg1_15);
      });
      value_13.on("end", function () {});
      value_13.on("start", function () {
        exports.getControllerStatus();
      });
      value_13.init(SUBSCRIPTIONCLIENT_2);
      res.send({
        subscriptionId: subscriptionId_2
      });
    } else {
      exports.getControllerStatus().then(function (arg1_16) {
        return helper(arg1_16, arg3);
      }).then(function (arg1_17) {
        res.send(arg1_17);
      }).catch(function (error_3) {
        res.status(500).send({
          error: error_3.message
        });
      });
    }
  }
  router.get("/api/v1/zwave", rh.requireAuth("/director-readonly"), function (req_2, res_2) {
    helper_2(req_2, res_2);
  });
  router.get("/api/v1/zwave/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/api/v1/zwave/:id([0-9]+)", rh.requireAuth("/director-readonly"), director.checkDeviceId, function (req_3, res_3) {
    helper_2(req_3, res_3, Number(req_3.locals.id));
  });
  exports.removeNodeFromMesh = function (arg1_18) {
    return new Promise(function (resolve_6, reject_5) {
      var value_16 = director.onDataToUIWithTimeout(100123, function (arg1_19) {
        if (arg1_19.iddevice != 100123) return;
        var zwave_2 = (arg1_19.data || ({})).zwave;
        if (zwave_2 && zwave_2.command == "REMOVE_FROM_MESH") {
          if (zwave_2.abort == true && zwave_2.result == "success") {
            value_16({
              clear: true,
              removeListener: true
            });
            resolve_6(zwave_2);
          } else if (zwave_2.result == "busy" || zwave_2.result == "failure") {
            value_16({
              clear: true,
              removeListener: true
            });
            reject_5(zwave_2.result);
          }
        }
      }, function (arg1_20) {
        reject_5(arg1_20);
      }, 60000);
      dsdc(zwaveAgentID, "REMOVE_FROM_MESH", {
        actor: "agent",
        operation: arg1_18
      });
    });
  };
  router.post("/api/v1/zwave/remove", rh.requireAuth("/director-readonly"), function (req_4, res_4) {
    var value_17 = null;
    var SubscriptionClient_2 = req_4.body.SubscriptionClient;
    var value_18 = director.ItemTableIndexedByDevice[zwaveAgentID];
    if (!value_18) {
      res_4.status(400).send({
        error: "Zwave Agent not found."
      });
      return;
    }
    if (SubscriptionClient_2) {
      value_17 = ev.addSubscription({
        route: req_4.path,
        url: req_4.originalUrl
      });
      var subscriptionId_3 = value_17.initSubscription(req_4);
      value_17.addEvent({
        kind: "OnDataToUI",
        id: zwaveAgentID
      });
      value_17.on("OnDataToUI", function (arg1_21) {
        var value_19 = rh.getDerefValue("data.zwave", arg1_21) || ({});
        if (value_19.command == "AddRemoveNodeMsg") {
          if (value_19.result == "success") {
            if (value_19.actor == "daemon") {
              var value_20 = {
                status: "Start remove node timeout",
                timeout: value_19.timeout
              };
              value_17.emitToClient(value_20);
            }
            if (value_19.actor == "agent" && value_19.uuid) {
              dsdc(zwaveAgentID, "REMOVE_FROM_MESH", {
                actor: "agent",
                operation: "enter"
              });
              var value_20 = {
                status: "Removed node.",
                device: value_19.uuid
              };
              logger.info("Restarting zwave remove from mesh timer.");
              value_17.emitToClient(value_20);
            }
          } else {
            var value_20 = {
              status: value_19.result
            };
            value_17.emitToClient(value_20);
          }
        }
      });
      value_17.on("end", function () {
        dsdc(zwaveAgentID, "REMOVE_FROM_MESH", {
          actor: "agent",
          operation: "abort"
        });
      });
      value_17.on("start", function () {
        dsdc(zwaveAgentID, "REMOVE_FROM_MESH", {
          actor: "agent",
          operation: "enter"
        });
      });
      value_17.init(SubscriptionClient_2);
      res_4.send({
        subscriptionId: subscriptionId_3
      });
    } else {
      res_4.status(400).send({
        error: "Must subscribe to remove nodes."
      });
    }
  });
  router.get("/api/v1/zwave/remove/html", rh.requireAuth("/director-readonly"), function (req_5, res_5) {
    res_5.locals.type = "POST";
    rh.genericSubscription(req_5, res_5);
  });
  router.put("/api/v1/zwave/reset", rh.requireAuth("/director-readonly"), function (req_6, res_6) {
    exports.resetDefaults().then(function (arg1_22) {
      if (arg1_22 && arg1_22.result == "success") {
        res_6.send({});
      } else {
        res_6.status(400).send({
          error: arg1_22.result
        });
      }
    }).catch(function (error_4) {
      res_6.status(400).send({
        error: error_4.message
      });
    });
  });
  router.post("/api/v1/zwave/:id([0-9]+)", rh.requireAuth("/director-readonly"), function (req_7, res_7) {
    var number = Number(req_7.params.id);
    var value_21 = rh.stringToBoolean(req_7.body.zwaveEnabled);
    exports.selectController(number, value_21).then(function (arg1_23) {
      if (arg1_23 && arg1_23.result == "success") {
        res_7.send({
          deviceId: arg1_23.deviceid
        });
      } else {
        res_7.status(400).send({
          error: arg1_23.result
        });
      }
    }).catch(function (error_5) {
      res_7.status(400).send({
        error: error_5.message
      });
    });
  });
  var value = Promise.promisifyAll(require("child_process"));
  exports.zwaveCliCmd = function (arg1_24, arg2_4) {
    var value_22 = Promise.resolve();
    if (!arg1_24) {
      if (!exports.selectedServer) value_22 = exports.getControllerStatus().then(function (arg1_25) {
        return helper(arg1_25);
      }).then(function () {
        arg1_24 = exports.selectedServer;
      });
    }
    return Promise.all(value_22).then(function () {
      return new Promise(function (resolve_7, reject_6) {
        getNetworkBindings.getNetworkBindingsByDevice(arg1_24, function (arg1_26) {
          var addr_2 = arg1_26[0].addr;
          var value_23 = "echo 'connect " + addr_2 + "; " + arg2_4 + "; exit' | /control4/bin/zwavecli";
          if (process.platform == "darwin") value_23 = "ssh root@" + config.get("ip") + " \"" + value_23 + "\"";
          value.execAsync(value_23).then(function (arg1_27) {
            var value_24 = {};
            _.each(arg1_27.split(/\n/), function (arg1_28) {
              var value_25 = arg1_28.split(/,/);
              _.each(value_25, function (arg1_29) {
                var value_26 = arg1_29.split(/:/);
                if (value_26 && value_26.length > 0 && value_26[1] && value_26[0]) value_24[value_26[0].trim()] = value_26[1].trim();
              });
            });
            resolve_7({
              result: value_24
            });
          }).catch(function (error_6) {
            reject_6(error_6);
          });
        });
      });
    });
  };
  router.get("/api/v1/zwave/:id([0-9]+)/cmd", function (req_8, res_8) {
    var CMD_2 = req_8.query.CMD;
    exports.zwaveCliCmd(req_8.params.id, CMD_2).then(function (arg1_30) {
      res_8.send(arg1_30);
    }).catch(function (error_7) {
      res_8.status(400).send({
        error: error_7.message
      });
    });
  });
  router.get("/api/v1/zwave/:id([0-9]+)/addNode", function (req_9, res_9) {
    exports.zwaveCliCmd(req_9.params.id, "add node").then(function (arg1_31) {
      res_9.send(arg1_31);
    }).catch(function (error_8) {
      res_9.status(400).send({
        error: error_8.message
      });
    });
  });
  router.get("/api/v1/zwave/:id([0-9]+)/cancelAddNode", function (req_10, res_10) {
    exports.zwaveCliCmd(req_10.params.id, "add node abort").then(function (arg1_32) {
      res_10.send(arg1_32);
    }).catch(function (error_9) {
      res_10.status(400).send({
        error: error_9.message
      });
    });
  });
}
