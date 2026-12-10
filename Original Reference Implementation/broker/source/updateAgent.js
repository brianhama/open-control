// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var async = require("async");
var rh = require("./routeHelper.js");
var http = require("http");
var fs = require("fs-extra");
var sift = require("sift");
var Promise = require("bluebird");
var Path = require("path");
var request = require("request");
var requestPromise = Promise.promisify(request);
var exec = Promise.promisify(require("child_process").exec);
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var updateService = null;
var dsdc;
var dsc;
var EndOfLifeDevices;
var EndOfSupportDevices;
var SlaveOnlyControllers;
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  updateService = require("./updatesWS.js");
  updateService.init();
  if (!dsdc) dsdc = director.sendDeviceCommandPromise;
  if (!dsc) dsc = director.sendCommandPromise;
  loadFiles().then(function () {
    logger.info("updateAgent: Loaded device text files.");
    setupRoutes();
  });
  return router;
};
function loadFiles() {
  return rh.loadCSV("EndOfLifeDevices.txt").then(function (arg1) {
    EndOfLifeDevices = {};
    _.each(arg1, function (arg1_2, arg2) {
      EndOfLifeDevices[arg1_2[0]] = arg1_2[1];
    });
  }).then(function () {
    return rh.loadLines("EndOfSupportDevices.txt");
  }).then(function (EndOfSupportDevicesArg) {
    EndOfSupportDevices = EndOfSupportDevicesArg;
  }).then(function () {
    return rh.loadLines("SlaveOnlyControllers.txt");
  }).then(function (SlaveOnlyControllersArg) {
    SlaveOnlyControllers = SlaveOnlyControllersArg;
  }).catch(function (error_2) {
    logger.error("Unable to load EOL/EOS text files", error_2.message);
  });
}
function setupRoutes() {
  function helper(arg1_3) {
    return new Promise(function (resolve_2, reject_2) {
      var value_2 = director.onDataToUIWithTimeout(100116, function (arg1_4) {
        if (arg1_4.iddevice == 100116 && arg1_4.data && arg1_4.data.updateagent && arg1_4.data.updateagent.status == "versions_available") {
          value_2({
            clear: true,
            removeListener: true
          });
          resolve_2(arg1_4.data);
        }
      }, function (arg1_5) {
        reject_2(new Error("Error getting Versions from Update Manager (" + arg1_5 + ")"));
      }, 10000);
      dsdc(100116, "GET_VERSIONS_ASYNC", {
        URL: arg1_3
      });
    }).then(function (arg1_6) {
      var updateagent_2 = arg1_6.updateagent;
      var items = [];
      if (updateagent_2.version) {
        items = updateagent_2.version;
        if (!Array.isArray(items)) items = [items];
      }
      if (updateagent_2.type == "UNKNOWN") return Promise.reject(new Error("An error occurred trying to query available versions."));
      return Promise.resolve(items.sort().reverse());
    }).timeout(60000);
  }
  function helper_2(arg1_7, arg2_2) {
    var value_3 = arg1_7.split("-");
    var value_4 = arg2_2.split("-");
    var value_5 = value_3[0].split(".");
    var value_6 = value_4[0].split(".");
    if (value_3.length < 2 || value_4.length < 2 || value_5.length < 4 || value_5.length < 4) {
      return 0;
    }
    for (var value_7 = 0; value_7 < 4; value_7++) {
      var value_8 = parseInt(value_6[value_7]) - parseInt(value_5[value_7]);
      if (value_8 != 0) {
        return value_8;
      }
    }
    return 0;
  }
  function helper_3(arg1_8, arg2_3, arg3) {
    logger.error(arg2_3);
    arg1_8.status(arg3).send({
      error: arg2_3
    });
  }
  function helper_4(arg1_9) {
    var value_9 = "";
    if (arg1_9) value_9 = arg1_9; else value_9 = config.get("updatemanager.update_url");
    return value_9;
  }
  function helper_5(arg1_10, arg2_4) {
    var value_10 = /\/Updates2x[^\/]*\//i;
    if (arg2_4 == "release") {
      return arg1_10.replace(value_10, "/Updates2x/");
    } else {
      return arg1_10.replace(value_10, "/Updates2x-" + arg2_4 + "/");
    }
  }
  function helper_6(arg1_11) {
    return dsc("GetVersionInfo", {}, false).then(function (arg1_12) {
      var versions_2 = rh.parseXML(arg1_12).c4soap.versions;
      var version_2 = _.find(versions_2.version, function (arg1_13) {
        return arg1_13.name == "Director";
      }).version;
      return Promise.resolve(version_2);
    });
  }
  router.get("/url", rh.requireAuth("/director-readonly"), function (req, res) {
    res.send({
      url: updateService.url
    });
  });
  var node_cache = require("node-cache");
  var node_cache_2 = new node_cache({
    useClones: false
  });
  var value = {};
  node_cache_2.on("expired", function (arg1_14) {
    logger.info("expired ", arg1_14, " from versions_available cache");
  });
  function helper_7(arg1_15) {
    return helper_6(arg1_15).then(function (arg1_16) {
      return helper(arg1_15).then(function (arg1_17) {
        var value_11 = {
          versions: arg1_17,
          url: arg1_15,
          primaryControllerVersion: arg1_16
        };
        value_11.primaryControllerUpdateAvailable = false;
        _.each(arg1_17, function (arg1_18) {
          if (arg1_18 > arg1_16) {
            value_11.primaryControllerUpdateAvailable = true;
          }
        });
        return value_11;
      });
    });
  }
  router.get("/versions_available", rh.requireAuth("/director-readonly"), function (req_2, res_2) {
    var value_12 = helper_4(req_2.query.URL);
    if (req_2.query.REPOSITORY && req_2.query.REPOSITORY != "") {
      value_12 = helper_5(value_12, req_2.query.REPOSITORY);
    }
    var value_13 = req_2.headers["user-agent"] === "OvrC-Hub";
    var originalUrl_2 = req_2.originalUrl;
    if (!value[originalUrl_2]) value[originalUrl_2] = {};
    if (value_13) {
      var value_14 = value[originalUrl_2];
      var value_15 = Math.floor(Math.random() * Math.floor((config.get("versionsAvailableDelay") || 60 * 60) * 1000));
      var value_16 = (config.get("versionsAvailableUpdateInterval") || 6 * 60 * 60) * 1000;
      if (!value_14.tid) {
        value_14.tid = setTimeout(() => {
          function helper_9() {
            helper_7(value_12).then(arg1_19 => {
              logger.info("Updating OvrC versions_available cache" + originalUrl_2);
              node_cache_2.set(originalUrl_2, arg1_19);
            }).catch(function (error_3) {
              clearTimeout(value_14.tid);
              clearInterval(value_14.tid);
              delete value_14.tid;
              logger.error("Unable to update OvrC versions_available cache", error_3);
            });
          }
          var value_17 = Math.floor(Math.random() * Math.floor(value_16));
          value_14.tid = setTimeout(() => {
            value_14.tid = setInterval(() => {
              helper_9();
            }, value_16);
            helper_9();
          }, value_17);
          helper_9();
        }, value_15);
        value_14.availableAt = Date.now() + value_15 + 5000;
      }
      node_cache_2.get(originalUrl_2, function (arg1_20, arg2_5) {
        if (arg2_5) {
          logger.info("Cache hit on versions_available cache" + originalUrl_2);
          res_2.send(arg2_5);
        } else {
          var value_18 = Math.floor((value_14.availableAt - Date.now()) / 1000);
          logger.info("OvrC requested versions available before they're cached.  Requesting retry after " + value_18);
          res_2.setHeader("Retry-After", value_18);
          res_2.status(503).send();
        }
      });
    } else {
      helper_7(value_12).then(arg1_21 => {
        res_2.send(arg1_21);
      }).catch(function (error_4) {
        res_2.status(400).send({
          error: error_4.message
        });
      });
    }
  });
  router.get("/versions_available/:package", rh.requireAuth("/director-readonly"), function (req_3, res_3) {
    async.series([function (arg1_22) {
      if (!director.directorItem) {
        director.updateDirectorInfo(arg1_22);
      } else {
        arg1_22();
      }
    }], function () {
      var name_on_update_web_service_2 = director.directorItem.config.name_on_update_web_service;
      var value_19 = req_3.query.INCLUDEEARLIERVERSIONS === "true";
      var value_20 = req_3.query.NEWERONLY === "true";
      var url_2 = updateService.url;
      if (req_3.query.REPOSITORY && req_3.query.REPOSITORY != "") {
        url_2 = helper_5(url_2, req_3.query.REPOSITORY);
      }
      sysman.Versions(function (arg1_23, arg2_6) {
        if (arg1_23) {
          res_3.status(400).send({
            error: arg1_23.message
          });
          return;
        }
        var value_21 = arg2_6[req_3.params.package];
        if (!value_21) {
          value_21 = "0";
        }
        var value_22 = {
          certificateCommonName: config.get("systemCommonName"),
          packageName: req_3.params.package,
          currentVersion: value_21,
          device: name_on_update_web_service_2,
          includeEarlierVersions: value_19
        };
        updateService.createClient(url_2, function (arg1_24, arg2_7) {
          if (arg1_24) {
            helper_3(res_3, "updates web service error: " + arg1_24.message, 400);
            return;
          }
          arg2_7.GetPackagesVersionsByName(value_22, function (arg1_25, arg2_8) {
            if (arg1_25) {
              res_3.status(400).send({
                error: arg1_25.message
              });
              return;
            }
            var items_2 = [];
            if (arg2_8.GetPackagesVersionsByNameResult && arg2_8.GetPackagesVersionsByNameResult.Version && Array.isArray(arg2_8.GetPackagesVersionsByNameResult.Version)) {
              for (var value_23 = 0; value_23 < arg2_8.GetPackagesVersionsByNameResult.Version.length; value_23++) {
                var value_24 = arg2_8.GetPackagesVersionsByNameResult.Version[value_23].Package.Url.split("/").slice(-2)[0];
                if (!value_20 || helper_2(value_24, value_21)) {
                  items_2.push(value_24);
                }
              }
              items_2.sort(helper_2).reverse();
            }
            res_3.send({
              versions: items_2
            });
          });
        });
      });
    });
  });
  router.get("/broker_aws_info", rh.requireAuth("/director"), function (req_4, res_4) {
    requestPromise({
      url: "https://dtideb.s3.amazonaws.com/broker.xml"
    }).then(function (arg1_26) {
      var version_3 = rh.parseXML(arg1_26.body).version;
      if (!director.directorItem) {
        return Promise.reject(new Error("Controller may not be registered"));
      }
      var name_on_update_web_service_3 = director.directorItem.config.name_on_update_web_service;
      var value_25 = _.find(version_3.devices.device, function (arg1_27) {
        return arg1_27.name == name_on_update_web_service_3;
      });
      var value_26 = _.find(value_25.packages.package, function (arg1_28) {
        return arg1_28.name == "c4-node-mods";
      });
      res_4.send(value_26);
    }).catch(function (error_5) {
      helper_3(res_4, "Error getting broker.xml information, error was " + error_5, 500);
    });
  });
  router.get("/cw_aws_info", rh.requireAuth("/director"), function (req_5, res_5) {
    requestPromise({
      url: "https://dtideb.s3.amazonaws.com/cwVersion.txt"
    }).then(function (arg1_29) {
      res_5.send({
        cwAwsVersion: arg1_29.body
      });
    }).catch(function (error_6) {
      helper_3(res_5, "Error getting CW version information, error was " + error_6, 500);
    });
  });
  router.post("", rh.requireAuth("/director"), function (req_6, res_6) {
    var value_27, value_28, value_29;
    value_27 = helper_4(req_6.body.url);
    if (req_6.body.email && req_6.body.email != "") value_28 = req_6.body.email;
    if (req_6.body.version) value_29 = req_6.body.version;
    director.sendAsyncDeviceCommand(100116, "START_UPDATE", {
      VERSION: value_29,
      URL: value_27,
      EMAIL: value_28
    }, function (arg1_30, arg2_9) {
      res_6.send({
        status: "Sent Update Request"
      });
    });
  });
  router.put("", rh.requireAuth("/director"), function (req_7, res_7) {
    if (req_7.body.command) {
      if (req_7.body.command == "cancel") {
        director.sendAsyncDeviceCommand(100116, "CANCEL_PENDING_UPDATE", {}, function (arg1_31, arg2_10) {
          res_7.send({
            status: "Sent Cancel Request"
          });
        });
      } else if (req_7.body.command == "install_package") {
        var value_30, value_31;
        if (req_7.body.name) {
          value_30 = req_7.body.name;
        }
        if (req_7.body.version) {
          value_31 = req_7.body.version;
        }
        var url_3 = updateService.url;
        if (req_7.body.repository && req_7.body.repository != "") {
          url_3 = helper_5(url_3, req_7.body.repository);
        }
        if (director.directorItem != null) {
          var name_on_update_web_service_4 = director.directorItem.config.name_on_update_web_service;
          getVersionInfo(function (arg1_32) {
            var value_33 = {
              certificateCommonName: config.get("systemCommonName"),
              packageName: value_30,
              currentVersion: arg1_32.Director.version,
              device: name_on_update_web_service_4,
              includeEarlierVersions: true
            };
            logger.info("update_manager getting package versions for " + value_30);
            updateService.createClient(url_3, function (arg1_33, arg2_11) {
              if (arg1_33) {
                helper_3(res_7, "updates web service error: " + arg1_33.message, 400);
                return;
              }
              arg2_11.GetPackagesVersionsByName(value_33, function (arg1_34, arg2_12) {
                if (arg1_34) {
                  helper_3(res_7, "update_manager error getting package versions for " + value_30 + ": " + arg1_34.message, 400);
                  return;
                }
                var value_34 = _.find(arg2_12.GetPackagesVersionsByNameResult.Version, function (arg1_35) {
                  return value_31 === arg1_35.Package.Url.split("/").slice(-2)[0];
                });
                if (value_34) {
                  director.sendAsyncDeviceCommand(100116, "INSTALL_PACKAGE", {
                    URL: value_34.Package.Url,
                    NAME: value_30,
                    SIZE: value_34.Package.Size,
                    CHECKSUM: value_34.Package.Checksum,
                    LOADABLE: value_34.Package.Loadable === "true" ? "1" : "0"
                  }, function (arg1_36, arg2_13) {
                    res_7.send({
                      status: "Sent INSTALL_PACKAGE command to Update Manager Agent for " + value_34.Package.Url
                    });
                  });
                } else {
                  helper_3(res_7, "The package " + value_30 + " and version " + value_31 + " is not available.", 400);
                }
              });
            });
          });
        } else {
          helper_3(res_7, "There is no identified director in the project.", 409);
        }
      } else if (req_7.body.command == "install_broker_from_aws") {
        var value_32 = null;
        logger.info("Getting broker version from AWS...");
        requestPromise({
          url: "https://dtideb.s3.amazonaws.com/broker.xml"
        }).then(function (arg1_37) {
          var version_4 = rh.parseXML(arg1_37.body).version;
          var name_on_update_web_service_5 = director.directorItem.config.name_on_update_web_service;
          var value_35 = _.find(version_4.devices.device, function (arg1_38) {
            return arg1_38.name == name_on_update_web_service_5;
          });
          var value_36 = _.find(value_35.packages.package, function (arg1_39) {
            return arg1_39.name == "c4-node-mods";
          });
          value_32 = value_36.fileName;
          var value_37 = value_32.match(/c4-node-mods_.*_(.*?)\.deb/)[1];
          logger.info("Downloading " + value_32);
          var value_38 = request({
            url: "https://dtideb.s3.amazonaws.com/c4-node-mods__" + value_37 + ".deb"
          });
          var value_39 = fs.createWriteStream("/packages/" + value_32);
          value_38.pipe(value_39);
          return new Promise(function (resolve_3, reject_3) {
            value_38.on("error", reject_3);
            value_39.on("close", resolve_3);
            value_39.on("error", reject_3);
          });
        }).then(function () {
          logger.info("Extracting " + value_32);
          var items_3 = ["md5sum /packages/" + value_32 + " > /packages/" + value_32 + ".md5sum", "dpkg -i /packages/" + value_32];
          return exec(items_3.join("; "));
        }).then(function (arg1_40) {
          console.log("stdout: " + arg1_40);
          res_7.send({
            status: "Updated using " + value_32 + ", then restarting broker"
          });
        }).delay(5000).then(function () {
          return exec("killall -9 node");
        }).catch(function (error_7) {
          helper_3(res_7, "Error updating to " + value_32 + ", error was " + error_7, 500);
        });
      } else if (req_7.body.command == "install_cw_from_aws") {
        var value_32 = null;
        requestPromise({
          url: "https://dtideb.s3.amazonaws.com/cwVersion.txt"
        }).then(function (arg1_41) {
          value_32 = "cw_" + arg1_41.body.trim() + ".deb";
          logger.info("Downloading " + value_32);
          var value_40 = request({
            url: "https://dtideb.s3.amazonaws.com/cw_.deb"
          });
          var value_41 = fs.createWriteStream("/packages/" + value_32);
          value_40.pipe(value_41);
          return new Promise(function (resolve_4, reject_4) {
            value_40.on("error", reject_4);
            value_41.on("error", reject_4);
            value_41.on("close", resolve_4);
          });
        }).then(function () {
          logger.info("Extracting " + value_32);
          var items_4 = ["md5sum /packages/" + value_32 + " > /packages/" + value_32 + ".md5sum", "dpkg -i /packages/" + value_32];
          return exec(items_4.join("; "));
        }).then(function (arg1_42) {
          console.log("stdout: " + arg1_42);
          res_7.send({
            status: "Updated using " + value_32
          });
        }).catch(function (error_8) {
          helper_3(res_7, "Error updating to " + value_32 + ", error was " + error_8, 500);
        });
      } else {
        helper_3(res_7, "Unrecognized command " + req_7.body.command, 400);
      }
    } else {
      helper_3(res_7, "No command", 400);
    }
  });
  function helper_8(arg1_43) {
    var value_42 = {
      canUpdate: true
    };
    if (SlaveOnlyControllers.indexOf(arg1_43) != -1) {
      value_42.message = "Device cannot be primary controller";
      value_42.canUpdate = false;
      return value_42;
    }
    if (EndOfSupportDevices.indexOf(arg1_43) != -1) {
      value_42.message = "Device no longer supported";
      value_42.canUpdate = false;
      return value_42;
    }
    if (EndOfLifeDevices[arg1_43]) {
      value_42.message = "Update not supported";
      value_42.eolversion = EndOfLifeDevices[arg1_43];
      value_42.canUpdate = false;
      return value_42;
    }
    return value_42;
  }
  router.get("", rh.requireAuth("/director-readonly"), function (req_8, res_8) {
    var value_43 = null;
    var SUBSCRIPTIONCLIENT_2 = req_8.query.SUBSCRIPTIONCLIENT;
    if (SUBSCRIPTIONCLIENT_2) {
      var value_43 = ev.addSubscription({
        route: req_8.path,
        url: req_8.originalUrl
      });
      var subscriptionId_2 = value_43.initSubscription(req_8);
      value_43.addEvent({
        kind: "OnDataToUI",
        id: 100116
      });
      value_43.on("OnDataToUI", function (arg1_44) {
        _.each(arg1_44.data, function (arg1_45, arg2_14) {
          if (arg1_45 && arg1_45.status && arg1_45.status == "device_status") {
            let value_46 = director.ItemTableIndexedByDevice[arg1_45.deviceid];
            if (value_46) {
              var value_44 = director.Items.projectItems.find({
                protocolId: arg1_45.deviceid,
                type: 7
              });
              value_44 = _.sortBy(value_44, "proxyOrder");
              arg1_45.name = value_46.name;
              arg1_45.devName = value_46.d;
              if (value_44.length > 0) {
                arg1_45.proxies = [];
                for (var value_45 = 0; value_45 < value_44.length; value_45++) {
                  arg1_45.proxies.push(value_44[value_45].id);
                }
              }
              arg1_45.model = value_46.model;
              arg1_45.update = helper_8(value_46.model);
            }
          }
          value_43.emitToClient(arg1_45);
        });
      });
      value_43.on("end", function () {});
      value_43.on("start", function () {
        async.series([function (arg1_46) {
          director.sendDeviceCommand(100116, "GET_DEVICES_STATUS", {}, function (arg1_47, arg2_15) {
            arg1_46();
          });
        }, function (arg1_48) {
          director.sendDeviceCommand(100116, "GET_AGENT_STATUS", {}, function (arg1_49, arg2_16) {
            arg1_48();
          });
        }, function (arg1_50) {
          director.sendDeviceCommand(100116, "GET_AGENT_STATE", {}, function (arg1_51, arg2_17) {
            arg1_50();
          });
        }], function (arg1_52, arg2_18) {});
      });
      value_43.init(SUBSCRIPTIONCLIENT_2);
      res_8.send({
        subscriptionId: subscriptionId_2
      });
    }
  });
  router.get("/html", rh.requireAuth("/director-readonly"), function (req_9, res_9) {
    res_9.locals.query = req_9.query;
    res_9.render("updateManagerProperties", {
      title: "UpdateManager Properties",
      open: "<*",
      close: "*>"
    });
  });
}
