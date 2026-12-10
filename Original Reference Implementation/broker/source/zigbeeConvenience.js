// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var async = require("async");
var rh = require("./routeHelper.js");
var http = require("http");
var Promise = require("bluebird");
var queueAndThrottle = require("./queueAndThrottle.js");
var sift = require("sift");
var Joi = require("joi");
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var updateService = null;
var dsdc = null;
var dsc = null;
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  if (!dsdc) dsdc = Promise.promisify(director.sendDeviceCommand);
  if (!dsc) dsc = Promise.promisify(director.sendCommand);
  setupRoutes();
  return router;
};
function setupRoutes() {
  exports.getZigbeeInfo = function (arg1, arg2) {
    return new Promise(function (resolve_2, reject) {
      var value_14 = {};
      var value_15 = typeof arg2 == "undefined" || arg2.allzigbee == true;
      async.parallel([function (arg1_2) {
        if (arg2.zserver || value_15) {
          var value_16 = rh.onWithTimeout(director, "OnZigbeeZserverChanged", function (arg1_3) {
            arg1_3 = rh.parseXMLinJSON(JSON.parse(JSON.stringify(arg1_3)));
            value_16({
              clear: true,
              removeListener: true
            });
            if (arg1_3.zserver && arg1_3.zserver.zserver_info && arg1_3.id == arg1) value_14.zserver = arg1_3.zserver.zserver_info;
            arg1_2();
          }, function (arg1_4) {
            console.log("error getting OnZigbeeZserverChanged", JSON.stringify(arg1_4));
            arg1_2(arg1_4);
          }, 10000);
          director.sendCommand("GetZigbeeZserverInfo", {
            iddevice: arg1
          }, true, function () {});
        } else arg1_2();
      }, function (arg1_5) {
        if (arg2.mesh || value_15) {
          var value_17 = rh.onWithTimeout(director, "OnZigbeeMeshChanged", function (arg1_6) {
            arg1_6 = rh.parseXMLinJSON(JSON.parse(JSON.stringify(arg1_6)));
            value_17({
              clear: true,
              removeListener: true
            });
            if (arg1_6.mesh && arg1_6.mesh.mesh_info && arg1_6.id == arg1) value_14.mesh = arg1_6.mesh.mesh_info;
            arg1_5();
          }, function (arg1_7) {
            console.log("error getting OnZigbeeMeshChanged", JSON.stringify(arg1_7));
            arg1_5(arg1_7);
          }, 10000);
          director.sendCommand("GetZigbeeMeshInfo", {
            iddevice: arg1
          }, true, function () {});
        } else arg1_5();
      }, function (arg1_8) {
        if (arg2.zaps || value_15) {
          var value_18 = rh.onWithTimeout(director, "OnZigbeeZapsChanged", function (arg1_9) {
            arg1_9 = rh.parseXMLinJSON(JSON.parse(JSON.stringify(arg1_9)));
            value_18({
              clear: true,
              removeListener: true
            });
            if (arg1_9.zaps && arg1_9.zaps.zaps && arg1_9.id == arg1) value_14.zaps = arg1_9.zaps.zaps;
            arg1_8();
          }, function (arg1_10) {
            console.log("error getting OnZigbeeZapsChanged", JSON.stringify(arg1_10));
            arg1_8(arg1_10);
          }, 10000);
          director.sendCommand("GetZigbeeZaps", {
            iddevice: arg1
          }, true, function (arg1_11) {});
        } else arg1_8();
      }, function (arg1_12) {
        if (arg2.znodes || value_15) {
          var value_19 = rh.onWithTimeout(director, "bZigbeeNodesChanged", function (arg1_13) {
            arg1_13 = rh.parseXMLinJSON(arg1_13);
            value_19({
              clear: true,
              removeListener: true
            });
            if (arg1_13.znodes && arg1_13.znodes.znodes && arg1_13.id == arg1) value_14.znodes = arg1_13.znodes.znodes;
            arg1_12();
          }, function (arg1_14) {
            console.log("error getting bZigbeeNodesChanged", JSON.stringify(arg1_14));
            arg1_12(arg1_14);
          }, 10000);
          director.getZigbeeNodeInfo(arg1);
        } else arg1_12();
      }], function (arg1_15, arg2_2) {
        if (arg1_15) {
          reject(arg1_15);
          return;
        }
        rh.traverse(value_14, function (arg1_16, arg2_3) {
          if (arg1_16 == "id_" && (typeof arg2_3.id_ == "number" || typeof arg2_3.id_ == "string")) {
            var value_20 = String(arg2_3.id_);
            arg2_3.id_ = rh.getZigbeeAddress(value_20);
          }
        });
        resolve_2(value_14);
      });
    });
  };
  function helper(arg1_17, arg2_4) {
    callback(arg2_4).then(function (arg1_18) {
      arg1_17(null, arg1_18);
      return null;
    }).catch(function (error_2) {
      logger.info("Error fetching Zserver status: " + error_2.message);
      arg1_17(error_2);
    });
  }
  var value_2 = queueAndThrottle.queue({
    queuedFunction: helper,
    queueName: "getzserverStatus",
    queueStartDelay: 250,
    queueRestartDelay: 5000
  });
  var value_3 = exports.queuedGetZserverStatus = function (arg1_19, arg2_5) {
    console.log("Enqueuing zigbee info request");
    value_2.enqueue(arg1_19, arg2_5);
  };
  exports.getZigbeeStatusForZserver = function (idArg, arg2_6) {
    var value_21 = {};
    value_21.id = idArg;
    value_21.meshStatus = -1;
    return new Promise(function (resolve_3, reject_2) {
      if (!idArg) {
        reject_2(new Error("no device Id specified"));
      }
      resolve_3({});
    }).then(function () {
      return dsdc(idArg, "GET_ZSERVER_ENABLED_EX", {});
    }).then(function (arg1_20) {
      value_21.zserverEnabledEx = rh.parser.toJson(arg1_20, {
        sanitize: false,
        object: true
      }).c4soap.zserver2;
      if (value_21.zserverEnabledEx == "Running") value_21.foundRunningZserver = true;
      return dsdc(idArg, "GET_ZAP_STATUS_EX", {});
    }).then(function (arg1_21) {
      value_21.zapStatusEx = rh.parser.toJson(arg1_21, {
        sanitize: false,
        object: true
      }).c4soap.zap;
      return dsdc(idArg, "GET_ZSERVER_USER_STATE_EX", {});
    }).then(function (arg1_22) {
      value_21.zserverUserStateEx = rh.parser.toJson(arg1_22, {
        sanitize: false,
        object: true
      }).c4soap.zserver2;
      return dsdc(idArg, "GET_ZSERVER_CHANNEL_EX", {});
    }).then(function (arg1_23) {
      value_21.zserverChannel = rh.parser.toJson(arg1_23, {
        sanitize: false,
        object: true
      }).c4soap.zserverchannel;
      return dsdc(idArg, "GET_ZAP_INFO", {});
    }).then(function (arg1_24) {
      var zap_2 = rh.parser.toJson(arg1_24, {
        sanitize: false,
        object: true
      }).c4soap.zap;
      if (zap_2) {
        value_21.zapIsCoordinator = zap_2.coordinator;
        value_21.zapEnabled = zap_2.enabled;
        value_21.zapOwner = zap_2.owner;
      }
      return Promise.resolve();
    }).then(function () {
      if (idArg && value_21.zserverChannel != "-1" && value_21.zserverEnabledEx == "Running") {
        var value_22 = false;
        var value_23 = false;
        if (!arg2_6 || Object.keys(arg2_6).length == 0) {
          arg2_6 = {
            mesh: true
          };
          value_22 = true;
          value_23 = true;
        } else if (!arg2_6.mesh) {
          value_23 = true;
          arg2_6.mesh = true;
        }
        if (arg2_6.mesh == false) {
          return Promise.resolve(value_21);
        }
        return exports.getZigbeeInfo(idArg, arg2_6).then(function (zigbeeInfoArg) {
          if (zigbeeInfoArg.mesh && zigbeeInfoArg.mesh.status_) value_21.meshStatus = zigbeeInfoArg.mesh.status_;
          if (!value_22) {
            value_21.zigbeeInfo = zigbeeInfoArg;
          }
          if (!value_23) {
            if (value_21.zigbeeInfo && value_21.zigbeeInfo.mesh) delete value_21.zigbeeInfo.mesh;
          }
          return value_21;
        }).catch(function (error_3) {
          logger.warn(error_3);
          return value_21;
        });
      }
      return Promise.resolve(value_21);
    });
  };
  exports.getAllZigbeeDevStatus = function (arg1_25, arg2_7, arg3) {
    var value_24 = {};
    return new Promise(function (resolve_4, reject_3) {
      if (Array.isArray(arg2_7) == false) {
        resolve_4(value_24);
        return;
      }
      var value_25 = false;
      async.eachSeries(arg2_7, function (arg1_26, arg2_8) {
        logger.info("Looking for running zserver at ", arg1_26);
        value_24[arg1_26] = {};
        let value_26 = value_24[arg1_26];
        if (arg3 && value_25) {
          arg2_8();
          return;
        }
        exports.getZigbeeStatusForZserver(arg1_26, arg1_25).then(function (arg1_27) {
          if (arg1_27 && arg1_27.foundRunningZserver) {
            value_25 = true;
            _.each(arg1_27, function (arg1_28, arg2_9) {
              value_26[arg2_9] = arg1_28;
            });
          }
          arg2_8();
        }).catch(function (error_4) {
          arg2_8(error_4);
        });
      }, function (arg1_29, arg2_10) {
        if (arg1_29) {
          reject_3(arg1_29);
          return;
        }
        resolve_4(value_24);
      });
    });
  };
  exports.getZservers = function () {
    var items_2 = [];
    return dsc("GetAllZservers", {}, false).then(function (arg1_30) {
      var value_27 = rh.parseXML(arg1_30);
      var items_3 = [];
      if (value_27 && value_27.c4soap && value_27.c4soap.zservers) {
        items_3 = value_27.c4soap.zservers.deviceid;
        if (!Array.isArray(items_3)) items_3 = [items_3];
        return dsc("GetZservers", {}, false).then(function (arg1_31) {
          var value_28 = rh.parseXML(arg1_31);
          var items_4 = [];
          if (value_28 && value_28.c4soap && value_28.c4soap.zservers && value_28.c4soap.zservers.deviceid) {
            items_4 = value_28.c4soap.zservers.deviceid;
            if (!Array.isArray(items_4)) items_4 = [items_4];
            director.DeviceZServersTable = items_4;
            console.log("zservers: ", items_4);
          }
          _.each(items_3, function (arg1_32, arg2_11) {
            if (items_4.indexOf(arg1_32) != -1) {
              items_2.push({
                id: arg1_32,
                enabled: true
              });
            } else {
              items_2.push({
                id: arg1_32,
                enabled: false
              });
            }
          });
          return Promise.resolve(items_2);
        });
      } else return Promise.resolve([]);
    });
  };
  function helper_2(arg1_33) {
    return dsdc(arg1_33, "GET_IS_IDENTIFIED", {}).then(function (arg1_34) {
      var value_29 = rh.parser.toJson(arg1_34, {
        sanitize: false,
        object: true
      });
      console.log("is identified:", JSON.stringify(value_29));
      if (value_29.c4soap.network_status) return Promise.resolve(value_29.c4soap.network_status.identified); else return Promise.resolve(false);
    });
  }
  const callback = async arg1_35 => {
    const value_30 = await exports.getZservers();
    const items_5 = [];
    for (const value_31 of value_30) {
      const value_32 = await helper_2(value_31.id);
      if (value_32) {
        const value_33 = await exports.getZigbeeStatusForZserver(value_31.id, arg1_35);
        if (value_33) {
          const value_34 = director.ItemTableIndexedByDevice[value_33.id];
          if (value_34) {
            value_33.name = value_34.name;
          }
        }
        items_5.push(value_33);
      }
    }
    return _.compact(items_5);
  };
  router.get("/api/v1/zigbee", rh.requireAuth("/director-readonly"), function (req_2, res_2) {
    var SUBSCRIPTIONCLIENT_2 = req_2.query.SUBSCRIPTIONCLIENT;
    if (SUBSCRIPTIONCLIENT_2) {
      var subscription = ev.addSubscription({
        route: req_2.path,
        url: req_2.originalUrl
      });
      var subscriptionId_2 = subscription.initSubscription(req_2);
      let callback_2 = function () {
        value_3(function (arg1_36, arg2_12, arg3_2) {
          if (arg2_12) {
            logger.info("Error getting zserver status: " + JSON.stringify(arg2_12));
            subscription.emitToClient([]);
            return;
          }
          var value_35 = rh.compareObjects(items_6, arg3_2);
          if (value_35.length > 0 || arg3_2.length == 0) {
            items_6 = JSON.parse(JSON.stringify(arg3_2));
            subscription.emitToClient(value_35);
          }
        }, {
          mesh: false
        });
      };
      var items_6 = [];
      let items_7 = [];
      let callback_3 = function () {
        if (items_7.length > 0) {
          for (let value_38 of items_7) {
            subscription.removeEvent(value_38);
          }
        }
        items_7 = [{
          OnSystemEvent: "OnZigbeeMeshChanged"
        }, {
          OnSystemEvent: "OnProjectNew"
        }, "bProjectLoaded", "bZigbeeZserversUpdated"];
        for (let value_36 of items_6) {
          items_7.push({
            kind: "OnDataToUI",
            id: Number(value_36.id)
          });
        }
        for (let value_37 of items_7) {
          subscription.addEvent(value_37);
        }
      };
      subscription.on("bProjectLoaded", function (arg1_37) {
        value_3(function (arg1_38, arg2_13, items_6Arg) {
          if (arg2_13) {
            subscription.emitToClient({
              error: arg2_13
            });
            return;
          }
          subscription.emitToClient(items_6Arg);
          items_6 = items_6Arg;
          callback_3();
        });
      });
      subscription.on("OnSystemEvent", function (arg1_39) {
        if (arg1_39.evtName == "OnZigbeeMeshChanged") {
          var value_39 = JSON.parse(JSON.stringify(items_6));
          var value_40 = sift({
            id: arg1_39.id
          }, value_39)[0];
          if (value_40 && arg1_39.mesh && arg1_39.mesh.mesh_info) {
            value_40.meshStatus = arg1_39.mesh.mesh_info.status_;
            value_40.zserverChannel = arg1_39.mesh.mesh_info.channel_;
            var value_41 = rh.compareObjects(items_6, value_39);
            if (value_41.length > 0) {
              items_6 = value_39;
              subscription.emitToClient(value_41);
            }
          }
        } else if (arg1_39.evtName == "OnProjectNew") {
          logger.info("Project new during zigbee subscription.");
          var value_39 = [];
          var value_41 = rh.compareObjects(items_6, value_39);
          if (value_41.length > 0) {
            items_6 = JSON.parse(JSON.stringify(value_39));
            subscription.emitToClient(value_41);
          }
        }
      });
      subscription.on("bZigbeeZserversUpdated", function (arg1_40) {
        callback_2();
      });
      subscription.on("end", function () {});
      subscription.on("start", function () {
        value_3(function (arg1_41, arg2_14, arg3_3) {
          subscription.emitToClient(arg3_3);
          items_6 = JSON.parse(JSON.stringify(arg3_3));
          callback_3();
        });
      });
      subscription.init(SUBSCRIPTIONCLIENT_2);
      res_2.send({
        subscriptionId: subscriptionId_2
      });
    } else {
      value_3(function (arg1_42, arg2_15, arg3_4) {
        res_2.send(arg3_4);
      });
    }
  });
  router.get("/api/v1/zigbee/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/api/v1/zigbee/:id([0-9]+)", rh.requireAuth("/director-readonly"), function (req_3, res_3) {
    var id_2 = req_3.params.id;
    var value_42 = {};
    if (req_3.query.MESH) value_42.mesh = rh.stringToBoolean(req_3.query.MESH);
    if (req_3.query.ZSERVER) value_42.zserver = rh.stringToBoolean(req_3.query.ZSERVER);
    if (req_3.query.ZAPS) value_42.zaps = rh.stringToBoolean(req_3.query.ZAPS);
    if (req_3.query.ZNODES) value_42.znodes = rh.stringToBoolean(req_3.query.ZNODES);
    if (req_3.query.ALLZIGBEE) value_42.allzigbee = rh.stringToBoolean(req_3.query.ALLZIGBEE);
    var value_43 = director.ItemTableIndexedByDevice[id_2];
    if (!value_43) {
      res_3.status(400).send({
        error: "Invalid device Id specified"
      });
    }
    exports.getZigbeeStatusForZserver(id_2, value_42).then(function (arg1_43) {
      res_3.send(arg1_43);
    }).catch(function (error_5) {
      res_3.status(400).send({
        error: error_5
      });
    });
  });
  function helper_3(arg1_44, arg2_16) {
    return new Promise(function (resolve_5, reject_4) {
      var value_44 = "";
      var value_45 = "";
      var value_46 = "";
      if (arg2_16 && arg2_16.waitForMesh) {
        var value_47 = director.onDataToUIWithTimeout(arg1_44, function (arg1_45) {
          if (arg1_45.iddevice == arg1_44) {
            var data_2 = arg1_45.data;
            if (data_2 && data_2.hasOwnProperty("zserver2")) value_44 = data_2.zserver2;
            if (data_2 && data_2.hasOwnProperty("zserverchannel")) value_45 = data_2.zserverchannel;
            if (data_2 && data_2.hasOwnProperty("zap")) value_46 = data_2.zap;
            if (value_44 == "Not Running" && value_46 == "Not Running" && value_45 == "-1") {
              value_47({
                clear: true,
                removeListener: true
              });
              resolve_5();
            }
          }
        }, function (arg1_46) {
          reject_4(arg1_46);
        }, 90000);
      }
      director.sendCommand("ClearZigbeeProject", {
        iddevice: arg1_44
      }, false, function (arg1_47) {});
      if (!(arg2_16 && arg2_16.waitForMesh)) {
        resolve_5();
      }
    });
  }
  router.delete("/api/v1/zigbee/:id([0-9]+)", rh.requireAuth("/director-readonly"), function (req_4, res_4) {
    var id_3 = req_4.params.id;
    helper_3(id_3).then(function () {
      res_4.send({});
    }).catch(function (error_6) {
      res_4.status(400).send({
        error: error_6
      });
    });
  });
  function helper_4(idZapOwnerArg, arg2_17, arg3_5) {
    var items_8 = [];
    if (!arg3_5) arg3_5 = {
      zserverEnabled: true,
      zapEnabled: true,
      zapIsCoordinator: true
    };
    return new Promise(function (resolve_6, reject_5) {
      if (arg2_17.zserverEnabledEx == "Running" && arg3_5.zserverChannel) {
        director.sendAsyncDeviceCommand(idZapOwnerArg, "SET_ZSERVER_CHANNEL", {
          channel: arg3_5.zserverChannel
        }, function (arg1_48, arg2_18) {});
        items_8.push("Set zserver channel");
      }
      if (arg2_17.zserverEnabledEx == "Not Running" && arg3_5.zserverEnabled === true) {
        director.sendAsyncDeviceCommand(idZapOwnerArg, "SET_ZSERVER_STATE", {
          enable: 1,
          zigbee3: arg3_5.zigbee3 ? 1 : 0
        }, function (arg1_49, arg2_19) {});
        items_8.push("Enabled zserver2");
      }
      if (arg2_17.zserverEnabledEx == "Running" && arg3_5.zserverEnabled === false) {
        director.sendAsyncDeviceCommand(idZapOwnerArg, "SET_ZSERVER_STATE", {
          enable: arg3_5.zserverEnabled ? 1 : 0
        }, function (arg1_50, arg2_20) {});
        items_8.push("Disabled zserver2");
      }
      if (arg2_17.zapStatusEx != "Running" && arg3_5.zapEnabled === true) {
        if (!arg3_5.idZapOwner) arg3_5.idZapOwner = idZapOwnerArg;
        director.sendAsyncDeviceCommand(idZapOwnerArg, "ENABLE_ZAP", {
          coordinator: arg3_5.zapIsCoordinator ? 1 : 0,
          idowner: arg3_5.idZapOwner
        }, function (arg1_51, arg2_21) {});
        items_8.push("Enabled zap, coordinator: " + arg3_5.zapIsCoordinator);
      }
      if (arg2_17.zapStatusEx == "Running" && arg3_5.zapEnabled === false) {
        director.sendAsyncDeviceCommand(idZapOwnerArg, "DISABLE_ZAP", function (arg1_52, arg2_22) {});
        items_8.push("Disabled zap");
      }
      if (arg2_17.zapIsCoordinator == 1 && arg3_5.zapIsCoordinator === false) {
        director.sendAsyncDeviceCommand(idZapOwnerArg, "DISABLE_ZAP_AS_COORDINATOR", function (arg1_53, arg2_23) {});
        items_8.push("Disabled zap as coordinator");
      }
      if (arg2_17.zapStatusEx == "Running" && arg2_17.zapIsCoordinator == 0 && arg3_5.zapIsCoordinator === true) {
        director.sendAsyncDeviceCommand(idZapOwnerArg, "ENABLE_ZAP_AS_COORDINATOR", function (arg1_54, arg2_24) {});
        items_8.push("Enabled existing zap as coordinator");
      }
      resolve_6(items_8);
    });
  }
  router.put("/api/v1/zigbee/:id([0-9]+)", rh.requireAuth("/director-readonly"), function (req_5, res_5) {
    var id_4 = req_5.params.id;
    var optionalParam = rh.getOptionalParam(req_5.body, "zapEnabled", "boolean");
    var optionalParam_2 = rh.getOptionalParam(req_5.body, "idZapOwner");
    var optionalParam_3 = rh.getOptionalParam(req_5.body, "zapIsCoordinator", "boolean");
    var optionalParam_4 = rh.getOptionalParam(req_5.body, "zserverEnabled", "boolean");
    var optionalParam_5 = rh.getOptionalParam(req_5.body, "idNewZserver");
    var optionalParam_6 = rh.getOptionalParam(req_5.body, "idNewCoordinator");
    var optionalParam_7 = rh.getOptionalParam(req_5.body, "zserverChannel");
    var optionalParam_8 = rh.getOptionalParam(req_5.body, "zigbee3", "boolean");
    var value_48 = {
      zapEnabled: optionalParam,
      zapIsCoordinator: optionalParam_3,
      zserverEnabled: optionalParam_4,
      idZapOwner: optionalParam_2,
      zserverChannel: optionalParam_7,
      zigbee3: optionalParam_8
    };
    logger.info("Modifying mesh on ", id_4, " with options: ", value_48);
    if (optionalParam_6 && optionalParam_5) {
      res_5.send({
        error: "Can move zserver or coordinator but not both at once."
      });
      return;
    }
    exports.getZigbeeStatusForZserver(id_4).then(function (arg1_55) {
      if (optionalParam_5 || optionalParam_6) {
        callback().then(function (arg1_56) {
          if (optionalParam_5) {
            _.each(arg1_56, function (arg1_57) {
              if (arg1_57.zapIsCoordinator && arg1_57.zapOwner == id_4) {
                optionalParam_6 = arg1_57.id;
              }
            });
            var value_49 = {
              id_old_zserver: id_4,
              id_new_zserver: optionalParam_5,
              id_coordinator: optionalParam_6
            };
            director.DeviceZServersTable.splice(director.DeviceZServersTable.indexOf(id_4), 1);
            dsc("MoveZServer", value_49, false).then(function (arg1_58) {
              var $t_2 = rh.parser.toJson(arg1_58, {
                sanitize: false,
                object: true,
                coerce: false
              }).c4soap.$t;
              res_5.send({
                result: $t_2
              });
            });
            return;
          }
          if (optionalParam_6) {
            var value_50;
            _.each(arg1_56, function (arg1_59) {
              if (arg1_59.id == id_4) {
                value_50 = arg1_59.id;
              }
            });
            var value_51 = {
              id_old_coordinator: value_50,
              id_new_coordinator: optionalParam_6
            };
            dsc("MoveMesh", value_51, false).then(function (arg1_60) {
              var $t_3 = rh.parser.toJson(arg1_60, {
                sanitize: false,
                object: true,
                coerce: false
              }).c4soap.$t;
              res_5.send({
                result: $t_3
              });
            }).catch(function (error_7) {
              res_5.status(400).send({
                error: error_7.message
              });
            });
            return;
          }
        }).catch(function (error_8) {
          logger.info("Error getting zserver status: ", error_8);
        });
        return;
      }
      helper_4(id_4, arg1_55, value_48).then(function (arg1_61) {
        res_5.send({
          result: arg1_61
        });
      }).catch(function (error_9) {
        res_5.status(400).send({
          error: error_9
        });
      });
    }).catch(function (error_10) {
      res_5.status(400).send({
        error: error_10
      });
    });
  });
  var navigatorCache = require("./navigatorCache.js");
  var value_4 = navigatorCache.passThroughCache({
    cacheName: "zigbeediagnostics"
  });
  var value_5 = {};
  var value_6;
  function helper_5(arg1_62, arg2_25, arg3_6, arg4, arg5, arg6) {
    if (typeof arg6 == "undefined") arg6 = "<variables><count>0</count><item_version>0</item_version></variables>";
    if (typeof arg5 == "undefined") arg5 = 0;
    return director.sendCommandPromise("NetworkHealth", {
      iddevice: arg2_25,
      variables_: {
        type: "xml",
        value: arg6
      },
      operation_: arg1_62,
      windowSize_: arg5,
      interval_: arg3_6,
      duration_: arg4
    }, false);
  }
  router.post("/api/v1/zigbee/:id([0-9]+)/node_health/window/:histogram", rh.requireAuth("/director-readonly"), function (req_6, res_6) {
    if (["RebootHistogram", "MessageFailHistogram"].indexOf(req_6.params.histogram) == -1) {
      res_6.status(400).send({
        error: "Can only adjust the RebootHistogram or the MessageFailHistogram"
      });
      return;
    }
    const value_53 = {
      window: Joi.number().min(1)
    };
    var number_2 = Number(req_6.params.id);
    var value_52 = Joi.validate(req_6.body, value_53);
    if (value_52.error) {
      res_6.status(400).send({
        error: value_52.error.message
      });
      return;
    }
    var window_2 = req_6.body.window;
    helper_5("setWindowSize", number_2, 0, 0, window_2, "<variables><count>1</count><item_version>0</item_version><item>" + req_6.params.histogram + "</item></variables>").then(function (arg1_63) {
      res_6.send(arg1_63);
    }).catch(function (error_11) {
      res_6.status(400).send({
        error: error_11
      });
    });
  });
  router.delete("/api/v1/zigbee/:id([0-9]+)/node_health", rh.requireAuth("/director-readonly"), function (req_7, res_7) {
    var counters_2 = req_7.body.counters;
    var number_3 = Number(req_7.params.id);
    const keys_2 = Joi.object().keys({
      counters: Joi.array().min(1).items(Joi.string().valid("reboot.cumulative_count", "outbound_route_failures.cumulative_count", "inbound_route_failures.cumulative_count").required()).required()
    });
    var value_54 = Joi.validate(req_7.body, keys_2);
    if (value_54.error) {
      res_7.status(400).send({
        error: value_54.error.message
      });
      return;
    }
    let value_55 = "<variables> <count>" + counters_2.length + "</count> <item_version>0</item_version>";
    for (let value_56 of counters_2) {
      value_55 += "<item>" + value_56 + "</item>";
    }
    value_55 += "</variables>";
    return director.sendCommandPromise("NetworkHealth", {
      iddevice: number_3,
      variables_: {
        type: "xml",
        value: value_55
      },
      operation_: "resetCounters",
      interval_: 0,
      windowSize_: 0,
      duration_: 0
    }, false).then(function () {
      res_7.send({});
    });
  });
  var value_7;
  var value_8;
  router.get("/api/v1/zigbee/:id([0-9]+)/node_health", rh.requireAuth("/director-readonly"), function (req_8, res_8) {
    var SUBSCRIPTIONCLIENT_3 = req_8.query.SUBSCRIPTIONCLIENT;
    value_7 = Number(req_8.query.INTERVAL || 10);
    value_8 = Number(req_8.query.DURATION || 300);
    var number_4 = Number(req_8.params.id);
    var value_57 = req_8.baseUrl + req_8.path + JSON.stringify(_.omit(req_8.query, ["SUBSCRIPTIONCLIENT", "JWT", "INTERVAL", "DURATION"]));
    if (!number_4 || director.DeviceZServersTable.indexOf(number_4) == -1) {
      res_8.status(400).send({
        error: "Must include a valid zserver id"
      });
      return;
    }
    if (SUBSCRIPTIONCLIENT_3) {
      var value_58;
      var value_59 = false;
      value_4.start({
        cacheKey: value_57,
        req: req_8,
        res: res_8,
        setupRouteListeners: function (arg1_64) {
          value_58 = function (arg1_65) {
            if (arg1_65.id == number_4 && arg1_65.data && arg1_65.data.ZclientSigNetworkHealth && arg1_65.data.ZclientSigNetworkHealth.operation_ == "startNodesContinuousResponse") {
              let value_60 = {};
              if (arg1_65.data.ZclientSigNetworkHealth.NetworkHealth && arg1_65.data.ZclientSigNetworkHealth.NetworkHealth.healthItemData) {
                value_6 = arg1_65.data.ZclientSigNetworkHealth.NetworkHealth.healthItemData.NetworkHealthItemData;
              }
              let nodeHealth__2 = arg1_65.data.ZclientSigNetworkHealth.NetworkHealth.nodeHealth_;
              if (nodeHealth__2.count == 0) {
                value_60.nodeHealth = [];
              }
              if (value_6 && !value_59) {
                value_60.healthItemMetaData = value_6;
                value_59 = true;
              }
              if (nodeHealth__2.count > 0) {
                let item_2 = nodeHealth__2.item;
                if (!value_5[number_4]) value_5[number_4] = {};
                if (!Array.isArray(item_2)) item_2 = [item_2];
                var items_9 = [];
                for (let value_61 of item_2) {
                  let value_62 = {
                    id: value_61.id,
                    healthItem: value_61.healthItem.NetworkHealthItem
                  };
                  items_9.push(value_62);
                  value_5[number_4][value_61.id] = value_62;
                }
                value_60.nodeHealth = items_9;
              }
              if (Object.keys(value_60).length > 0) {
                arg1_64(value_60);
              }
            } else if (arg1_65.evtName == "OnZigbeeNodeOffline") {
              setTimeout(function () {
                delete value_5[number_4];
                helper_5("startNodesContinuous", number_4, value_7, value_8);
              }, 10 * 1000);
            } else if (arg1_65.evtName == "OnZigbeeNodeOnline" || arg1_65.id == number_4 && arg1_65.data && arg1_65.data.ZclientSigNetworkHealth && arg1_65.data.ZclientSigNetworkHealth.operation_ == "stopNodesContinuousResponse") {
              delete value_5[number_4];
              helper_5("startNodesContinuous", number_4, value_7, value_8);
            }
          };
          director.on("OnZigbeeNetworkHealth", value_58);
          director.on("OnZigbeeNodeOnline", value_58);
          director.on("OnZigbeeNodeOffline", value_58);
          var callback_4 = function () {
            if (value_58) {
              director.removeListener("OnZigbeeNetworkHealth", value_58);
              director.removeListener("OnZigbeeNodeOnline", value_58);
              director.removeListener("OnZigbeeNodeOffline", value_58);
            }
            helper_5("stopNodesContinuous", number_4, 0, 0);
            delete value_5[number_4];
          };
          return callback_4;
        },
        initCallback: function (arg1_66) {
          if (!value_5[number_4]) {
            helper_5("startNodesContinuous", number_4, value_7, value_8).catch(function (error_12) {
              logger.error(error_12);
              arg1_66({
                error: error_12
              });
            });
          } else {
            let items_10 = [];
            for (let value_63 in value_5[number_4]) {
              items_10.push(value_5[number_4][value_63]);
            }
            arg1_66({
              healthItemMetaData: value_6,
              nodeHealth: items_10
            });
          }
        }
      });
    } else {
      let value_64 = rh.onWithTimeout(director, "OnZigbeeNetworkHealth", function (arg1_67) {
        arg1_67 = rh.parseXMLinJSON(JSON.parse(JSON.stringify(arg1_67)));
        if (arg1_67.data.ZclientSigNetworkHealth && arg1_67.data.ZclientSigNetworkHealth.NetworkHealth) {
          value_64({
            clear: true,
            removeListener: true
          });
          let value_65;
          if (arg1_67.data.ZclientSigNetworkHealth.NetworkHealth.healthItemData) {
            value_65 = arg1_67.data.ZclientSigNetworkHealth.NetworkHealth.healthItemData.NetworkHealthItemData;
          }
          let nodeHealth__3 = arg1_67.data.ZclientSigNetworkHealth.NetworkHealth.nodeHealth_;
          if (!value_59 && nodeHealth__3.count == 0) {
            let value_66 = {
              nodeHealth: []
            };
            res_8.send(value_66);
          } else {
            nodeHealth__3 = nodeHealth__3.item;
            if (!Array.isArray(nodeHealth__3)) nodeHealth__3 = [nodeHealth__3];
            let value_67 = {
              nodeHealth: []
            };
            for (let value_68 of nodeHealth__3) {
              value_67.nodeHealth.push({
                id: value_68.id,
                healthItem: value_68.healthItem.NetworkHealthItem
              });
            }
            value_67.healthItemMetaData = value_65;
            res_8.send(value_67);
          }
        }
      }, function (arg1_68) {
        console.log("error getting OnZigbeeNetworkHealth", JSON.stringify(arg1_68));
        res_8.status(400).send({
          error: arg1_68
        });
      }, 10000);
      helper_5("getNodes", number_4, 0, 0).catch(function (error_13) {
        logger.error(error_13);
        res_8.status(400).send(error_13);
      });
    }
  });
  router.get("/api/v1/zigbee/:id([0-9]+)/node_health/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/api/v1/zigbee/node_health", function (req_9, res_9) {
    res_9.locals.query = req_9.query;
    res_9.render("node_health", {
      open: "<*",
      close: "*>"
    });
  });
  var value_9 = navigatorCache.passThroughCache({
    cacheName: "zapdiagnostics"
  });
  var value_10 = {};
  var value_11;
  var value_12;
  var value_13;
  router.get("/api/v1/zigbee/:id([0-9]+)/zap_health", rh.requireAuth("/director-readonly"), function (req_10, res_10) {
    var SUBSCRIPTIONCLIENT_4 = req_10.query.SUBSCRIPTIONCLIENT;
    value_12 = Number(req_10.query.INTERVAL || 10);
    value_13 = Number(req_10.query.DURATION || 300);
    var number_5 = Number(req_10.params.id);
    var value_69 = req_10.baseUrl + req_10.path + JSON.stringify(_.omit(req_10.query, ["SUBSCRIPTIONCLIENT", "JWT", "INTERVAL", "DURATION"]));
    if (!number_5 || director.DeviceZServersTable.indexOf(number_5) == -1) {
      res_10.status(400).send({
        error: "Must include a valid zserver id"
      });
      return;
    }
    if (SUBSCRIPTIONCLIENT_4) {
      var value_70;
      var value_71 = false;
      value_9.start({
        cacheKey: value_69,
        req: req_10,
        res: res_10,
        setupRouteListeners: function (arg1_69) {
          value_70 = function (arg1_70) {
            if (arg1_70.data && arg1_70.data.ZclientSigNetworkHealth && arg1_70.data.ZclientSigNetworkHealth.operation_ == "startZapsContinuousResponse") {
              let value_72 = {};
              if (arg1_70.data.ZclientSigNetworkHealth.NetworkHealth && arg1_70.data.ZclientSigNetworkHealth.NetworkHealth.healthItemData) {
                value_11 = arg1_70.data.ZclientSigNetworkHealth.NetworkHealth.healthItemData.NetworkHealthItemData;
              }
              if (!value_11) value_11 = [];
              if (value_11 && !value_71) {
                value_72.healthItemMetaData = value_11;
                value_71 = true;
              }
              let nodeHealth__4 = arg1_70.data.ZclientSigNetworkHealth.NetworkHealth.nodeHealth_;
              let item_3 = nodeHealth__4.item;
              if (!item_3) item_3 = [];
              if (!value_10[number_5]) value_10[number_5] = {};
              if (!Array.isArray(item_3)) item_3 = [item_3];
              var items_11 = [];
              for (let value_73 of item_3) {
                let value_74 = {
                  id: value_73.id,
                  healthItem: value_73.healthItem.NetworkHealthItem
                };
                items_11.push(value_74);
                value_10[number_5][value_73.id] = value_74;
              }
              value_72.nodeHealth = items_11;
              arg1_69(value_72);
            } else if (arg1_70.data && arg1_70.data.ZclientSigNetworkHealth && arg1_70.data.ZclientSigNetworkHealth.operation_ == "stopZapsContinuousResponse") {
              delete value_10[number_5];
              helper_5("startZapsContinuous", number_5, value_12, value_13);
            }
          };
          director.on("OnZigbeeNetworkHealth", value_70);
          var callback_5 = function () {
            if (value_70) {
              director.removeListener("OnZigbeeNetworkHealth", value_70);
            }
            helper_5("stopZapsContinuous", number_5, 0, 0);
            delete value_10[number_5];
          };
          return callback_5;
        },
        initCallback: function (arg1_71) {
          if (!value_10[number_5]) {
            helper_5("startZapsContinuous", number_5, value_12, value_13).catch(function (error_14) {
              logger.error(error_14);
              arg1_71({
                error: error_14
              });
            });
          } else {
            let items_12 = [];
            for (let value_75 in value_10[number_5]) {
              items_12.push(value_10[number_5][value_75]);
            }
            arg1_71({
              healthItemMetaData: value_11,
              nodeHealth: items_12
            });
          }
        }
      });
    } else {
      let value_76 = rh.onWithTimeout(director, "OnZigbeeNetworkHealth", function (arg1_72) {
        arg1_72 = rh.parseXMLinJSON(JSON.parse(JSON.stringify(arg1_72)));
        if (arg1_72.data.ZclientSigNetworkHealth.NetworkHealth.nodeHealth_) {
          let item_4 = arg1_72.data.ZclientSigNetworkHealth.NetworkHealth.nodeHealth_.item;
          let value_77;
          if (arg1_72.data.ZclientSigNetworkHealth.NetworkHealth.healthItemData) {
            value_77 = arg1_72.data.ZclientSigNetworkHealth.NetworkHealth.healthItemData.NetworkHealthItemData;
          }
          if (!item_4) item_4 = [];
          if (!value_77) value_77 = [];
          if (!Array.isArray(item_4)) item_4 = [item_4];
          let value_78 = {
            nodeHealth: []
          };
          for (let value_79 of item_4) {
            value_78.nodeHealth.push({
              id: value_79.id,
              healthItem: value_79.healthItem.NetworkHealthItem
            });
          }
          value_78.healthItemMetaData = value_77;
          value_76({
            clear: true,
            removeListener: true
          });
          res_10.send(value_78);
        }
      }, function (arg1_73) {
        console.log("error getting OnZigbeeNetworkHealth", JSON.stringify(arg1_73));
        res_10.status(400).send({
          error: arg1_73
        });
      }, 10000);
      helper_5("getZaps", number_5, 0, 0).catch(function (error_15) {
        logger.error(error_15);
        res_10.status(400).send(error_15);
      });
    }
  });
  router.get("/api/v1/zigbee/:id([0-9]+)/zap_health/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
}
