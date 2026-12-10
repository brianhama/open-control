// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var http = require("http");
var Promise = require("bluebird");
var sift = require("sift");
var dsdc;
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var itemsRoutes = null;
var updateService = null;
var directorStatus = null;
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  directorStatus = require("./status");
  if (!dsdc) dsdc = Promise.promisify(director.sendDeviceCommand);
  setupRoutes();
  return router;
};
function checkBackup(arg1, arg2, arg3) {
  var value_2 = director.Items.projectItems.find({
    control: "control4_agent_backup"
  })[0];
  if (!value_2) {
    arg2.status(404).send({
      error: "No backup agent present."
    });
    return;
  }
  if (!arg1.locals) arg1.locals = {};
  arg1.locals.deviceId = value_2.id;
  arg1.locals.projItem = value_2;
  arg3();
}
function getLicenseReq(arg1_2, res) {
  var callback = function () {
    return new Promise(function (resolve_2, reject) {
      var value_3 = director.onDataToUIWithTimeout(arg1_2.locals.deviceId, function (arg1_3) {
        if (arg1_3.iddevice == arg1_2.locals.deviceId) {
          if (arg1_3.data && arg1_3.data.state_changed == "") {
            dsdc(arg1_2.locals.deviceId, "GET_STATE", {}).then(function (arg1_4) {
              var value_4 = rh.trimResponseXMLArray(arg1_4, "state");
              if (value_4 && value_4.license && value_4.license.indexOf("pending") == -1) {
                value_3({
                  clear: true,
                  removeListener: true
                });
                resolve_2(value_4);
              }
            });
          }
          if (arg1_3.data && arg1_3.data.error_message && arg1_3.data.error_message.indexOf("Unable to start operation Check License") != -1) {
            setTimeout(function () {
              logger.info("Retrying CHECK_LICENSE");
              dsdc(arg1_2.locals.deviceId, "CHECK_LICENSE", {
                FORCE_NOW: true
              });
            }, 1000);
          }
        }
      }, function (arg1_5) {
        reject(new Error("Error getting License (" + arg1_5.message + ")"));
      }, 10000);
      dsdc(arg1_2.locals.deviceId, "CHECK_LICENSE", {
        FORCE_NOW: true
      });
    });
  };
  callback().then(function (arg1_6) {
    res.send(arg1_6);
  }).catch(function (error_2) {
    res.status(400).send({
      error: error_2.message
    });
  });
}
function reqStatus(req, res_2) {
  var callback_2 = function () {
    return dsdc(req.locals.deviceId, "GET_STATE", {}).then(function (arg1_7) {
      var value_5 = rh.trimResponseXMLArray(arg1_7, "state");
      return Promise.resolve(value_5);
    });
  };
  callback_2().then(function (arg1_8) {
    var value_6 = null;
    var SUBSCRIPTIONCLIENT_2 = req.query.SUBSCRIPTIONCLIENT;
    if (SUBSCRIPTIONCLIENT_2) {
      var value_6 = ev.addSubscription({
        route: req.path,
        url: req.originalUrl
      });
      var subscriptionId_2 = value_6.initSubscription(req);
      value_6.addEvent({
        kind: "OnDataToUI",
        id: Number(req.locals.deviceId)
      });
      value_6.on("OnDataToUI", function (arg1_9) {
        if (arg1_9.data && arg1_9.data.state_changed == "") callback_2().then(function (arg1_10) {
          value_6.emitToClient(arg1_10);
        });
        if (arg1_9.data && arg1_9.data.error_message) {
          value_6.emitToClient({
            error: arg1_9.data.error_message
          });
        }
      });
      value_6.on("end", function () {});
      value_6.on("start", function () {
        value_6.emitToClient(arg1_8);
      });
      value_6.init(SUBSCRIPTIONCLIENT_2);
      res_2.send({
        subscriptionId: subscriptionId_2
      });
    } else {
      res_2.send(arg1_8);
    }
  });
}
function reqBackupList(req_2, res_3) {
  var callback_3 = function () {
    var value_7;
    return new Promise(function (resolve_3, reject_2) {
      var value_8 = director.onDataToUIWithTimeout(req_2.locals.deviceId, function (arg1_11) {
        if (arg1_11.iddevice == req_2.locals.deviceId) {
          if (arg1_11.data && arg1_11.data.backup_list_changed == "") {
            clearTimeout(value_7);
            value_8({
              clear: true,
              removeListener: true
            });
            resolve_3();
          }
          if (arg1_11.data && arg1_11.data.error_message && arg1_11.data.error_message.indexOf("Unable to start operation Refresh Backup List") != -1) {
            value_7 = setTimeout(function () {
              logger.info("Retrying REFRESH_BACKUP_LIST");
              dsdc(req_2.locals.deviceId, "REFRESH_BACKUP_LIST", {});
            }, 1000);
          }
        }
      }, function (arg1_12) {
        reject_2(new Error("Error getting Backup List (" + arg1_12 + ")"));
      }, 10000);
      dsdc(req_2.locals.deviceId, "REFRESH_BACKUP_LIST", {});
    }).catch(function (error_3) {
      logger.error("Unable to get backup list: ", error_3.message);
    }).then(function () {
      return dsdc(req_2.locals.deviceId, "GET_BACKUP_LIST", {}).then(function (arg1_13) {
        var value_9 = rh.trimResponseXMLArray(arg1_13, "backup_list.backup");
        if (value_9 === null) value_9 = [];
        if (!Array.isArray(value_9)) value_9 = [value_9];
        return Promise.resolve(value_9);
      });
    });
  };
  callback_3().then(function (arg1_14) {
    var value_10 = null;
    var SUBSCRIPTIONCLIENT_3 = req_2.query.SUBSCRIPTIONCLIENT;
    res_3.send(arg1_14);
  }).catch(function (error_4) {
    res_3.status(400).send({
      error: error_4.message
    });
  });
}
function reqBackupSetup(req_3, res_4) {
  var callback_4 = function () {
    return dsdc(req_3.locals.deviceId, "GET_SETUP", {}).then(function (arg1_15) {
      var value_11 = rh.trimResponseXMLArray(arg1_15, "backup_agent");
      return Promise.resolve(value_11);
    });
  };
  callback_4().then(function (arg1_16) {
    var value_12 = null;
    var SUBSCRIPTIONCLIENT_4 = req_3.query.SUBSCRIPTIONCLIENT;
    if (SUBSCRIPTIONCLIENT_4) {
      var value_12 = ev.addSubscription({
        route: req_3.path,
        url: req_3.originalUrl
      });
      var subscriptionId_3 = value_12.initSubscription(req_3);
      value_12.addEvent({
        kind: "OnDataToUI",
        id: Number(req_3.locals.deviceId)
      });
      value_12.on("OnDataToUI", function (arg1_17) {
        callback_4().then(function (arg1_18) {
          if (arg1_17.data && arg1_17.data.backup_options_changed == "") value_12.emitToClient({
            backup_options: arg1_18.backup_options
          }); else if (arg1_17.data && arg1_17.data.backup_schedule_changed == "") value_12.emitToClient({
            backup_schedule: arg1_18.backup_schedule
          }); else if (arg1_17.data && arg1_17.data.error_message) {
            value_12.emitToClient({
              error: arg1_17.data.error_message
            });
          } else value_12.emitToClient({
            backups_enabled: arg1_18.backups_enabled
          });
        });
      });
      value_12.on("end", function () {});
      value_12.on("start", function () {
        value_12.emitToClient(arg1_16);
      });
      value_12.init(SUBSCRIPTIONCLIENT_4);
      res_4.send({
        subscriptionId: subscriptionId_3
      });
    } else {
      res_4.send(arg1_16);
    }
  });
}
function setupRoutes() {
  router.get("/list", checkBackup, rh.requireAuth("/director-readonly"), function (req_4, res_5) {
    reqBackupList(req_4, res_5);
  });
  router.get("/list/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/license", checkBackup, getLicenseReq);
  router.get("/", checkBackup, rh.requireAuth("/director-readonly"), function (req_5, res_6) {
    reqStatus(req_5, res_6);
  });
  router.get("/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/setup", checkBackup, rh.requireAuth("/director-readonly"), function (req_6, res_7) {
    reqBackupSetup(req_6, res_7);
  });
  router.get("/setup/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  var value_13 = {
    INCLUDE_PROJECT_DATA: true,
    INCLUDE_PERSONAL_INFO: false,
    INCLUDE_DRIVERS: true,
    INCLUDE_MEDIA: false,
    INCLUDE_COVER_ART: false,
    INCLUDE_SCREEN_SAVER: false,
    INCLUDE_ANNOUNCEMENTS: false
  };
  function helper(arg1_19) {
    var optionalQueryParam = rh.getOptionalQueryParam(arg1_19.body.backup_options, null);
    if (optionalQueryParam != null) {
      var value_14 = _.clone(value_13);
      _.each(optionalQueryParam, function (arg1_20, arg2_2) {
        value_14[arg2_2.toUpperCase()] = arg1_20;
      });
      return dsdc(arg1_19.locals.deviceId, "SET_BACKUP_OPTIONS", value_14).then(function () {
        return Promise.resolve(value_14);
      });
    } else return Promise.resolve();
  }
  function helper_2(arg1_21, arg2_3) {
    if (typeof arg2_3 == "undefined") return Promise.resolve(); else return dsdc(arg1_21, "ENABLE_BACKUPS", {
      backups_enabled: {
        type: "string",
        value: arg2_3
      }
    });
  }
  router.post("/setup", checkBackup, rh.requireAuth("/director-readonly"), function (req_7, res_8) {
    var optionalParam = rh.getOptionalParam(req_7.body, "backups_enabled", "boolean");
    var backup_schedule_2 = req_7.body.backup_schedule;
    var optionalParam_2 = rh.getOptionalParam(req_7.body, "backup_now", "boolean");
    var optionalParam_3 = rh.getOptionalParam(req_7.body, "waitUntilFinished", "boolean");
    if (backup_schedule_2) {
      var value_15 = _.every(["days", "hour", "minute", "second"], function (arg1_22) {
        return backup_schedule_2.hasOwnProperty(arg1_22.toLowerCase());
      });
      if (!value_15 || typeof backup_schedule_2 != "object") {
        res_8.status(400).send({
          error: "Schedule requires days,hour,minute,second fields."
        });
        return;
      }
    }
    var value_16 = {};
    _.each(backup_schedule_2, function (arg1_23, arg2_4) {
      value_16[arg2_4.toLowerCase()] = arg1_23;
    });
    var value_17 = {};
    helper_2(req_7.locals.deviceId, optionalParam).then(function () {
      return helper(req_7);
    }).then(function (value_17Arg) {
      value_17 = value_17Arg;
      if (backup_schedule_2) return dsdc(req_7.locals.deviceId, "SET_BACKUP_SCHEDULE", value_16); else return Promise.resolve();
    }).then(function (arg1_24) {
      if (optionalParam_2) {
        directorStatus.updateProgressThrottled("projectBackup", 0, 1);
        var Promise_2 = new Promise(function (resolve_4, reject_3) {
          var value_18 = director.onDataToUIWithTimeout(req_7.locals.deviceId, function (arg1_25) {
            if (arg1_25.iddevice == req_7.locals.deviceId) {
              if (arg1_25.data && arg1_25.data.state_changed == "") {
                dsdc(req_7.locals.deviceId, "GET_STATE", {}).then(function (arg1_26) {
                  var value_19 = rh.trimResponseXMLArray(arg1_26, "state");
                  if (value_19 && value_19.previous_operation && value_19.previous_operation.name == "Upload Backup" && value_19.previous_operation.message == "Backup upload finished.") {
                    value_18({
                      clear: true,
                      removeListener: true
                    });
                    if (value_19.previous_operation.success == true) {
                      directorStatus.updateProgressThrottled("projectBackup", 1, 1);
                      resolve_4(value_19);
                    }
                  }
                  if (value_19 && value_19.current_operation && value_19.current_operation.name == "Create Backup") {
                    directorStatus.updateProgressThrottled("projectBackup", 20, 100);
                  }
                  if (value_19 && value_19.current_operation && value_19.current_operation.name == "Upload Backup") {
                    var value_20 = value_19.current_operation.progress || 0;
                    directorStatus.updateProgressThrottled("projectBackup", 20 + value_20 / 100 * 80, 100);
                  }
                });
              }
              if (arg1_25.data && arg1_25.data.error_message && arg1_25.data.error_message.indexOf("Unable to start operation Create Backup") != -1) {
                setTimeout(function () {
                  logger.info("Retrying CREATE_AND_UPLOAD_BACKUP");
                  dsdc(req_7.locals.deviceId, "CREATE_AND_UPLOAD_BACKUP", value_17);
                }, 5000);
              }
            }
          }, function (arg1_27) {
            reject_3(new Error("Error Creating and Uploading Backup (" + arg1_27.message + ")"));
          }, 300000);
          dsdc(req_7.locals.deviceId, "CREATE_AND_UPLOAD_BACKUP", value_17);
        });
        if (optionalParam_3) {
          return Promise_2.then(function (arg1_28) {
            res_8.send({});
          }).catch(function (error_5) {
            res_8.status(400).send({
              error: error_5.message
            });
          });
        }
      }
      res_8.send({});
    }).catch(function (error_6) {
      res_8.status(400).send({
        error: error_6.message
      });
    });
  });
  function helper_3(arg1_29, arg2_5, arg3_2) {
    itemsRoutes.getCommandParameters(arg1_29, arg2_5, arg3_2);
  }
  router.post("/commands", checkBackup, helper_3, rh.requireAuth("/director-readonly,/rooms"), checkBackup, function (req_8, res_9) {
    itemsRoutes.sendItemCommand(req_8, res_9);
  });
  router.get("/datatoui", rh.requireAuth("/director-readonly"), checkBackup, rh.parseQ, function (req_9, res_10) {
    itemsRoutes.itemDataToUI(req_9, res_10);
  });
  router.get("/datatoui/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
}
