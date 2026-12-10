// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var http = require("http");
var fs = require("fs");
var sift = require("sift");
var Path = require("path");
var url = require("url");
var Promise = require("bluebird");
var fs = Promise.promisifyAll(require("fs-extra"));
var dsdc;
var dsc;
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var updateService = null;
var itemsRoutes = null;
var dashboardConvenience;
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  dashboardConvenience = require("./dashboardConvenience.js");
  setupRoutes();
  return router;
};
function cleanupZones(arg1) {
  if (arg1 == "") arg1 = [];
  if (!Array.isArray(arg1)) arg1 = [arg1];
  _.each(arg1, function (arg1_2) {
    if (arg1_2.roomids) arg1_2.roomids = String(arg1_2.roomids).split(/,/).map(function (arg1_3) {
      return parseInt(arg1_3);
    }); else arg1_2.roomids = [];
    if (arg1_2.potential_roomids) arg1_2.potential_roomids = String(arg1_2.potential_roomids).split(/,/); else arg1_2.potential_roomids = [];
  });
  return arg1;
}
function getZones() {
  return director.sendManagerCommand({
    manager_command: "SendToZoneManager",
    command: "GET_ZONES",
    Params: {},
    async: false
  }).then(function (arg1_4) {
    var mediazones_2 = rh.parser.toJson(arg1_4, {
      sanitize: false,
      object: true,
      coerce: true
    }).c4soap.mediazones;
    if (mediazones_2.mediazone) mediazones_2 = mediazones_2.mediazone;
    mediazones_2 = cleanupZones(mediazones_2);
    return Promise.resolve(mediazones_2);
  });
}
function currentZones(req, arg2, arg3) {
  if (!req.locals) req.locals = {};
  var value_2 = false;
  if (req.query.STATUS) value_2 = true;
  var value_3 = false;
  if (req.query.ART) value_3 = true;
  getZones().then(function (zonesArg) {
    if (!value_2) {
      req.locals.zones = zonesArg;
      arg3();
    } else {
      exports.zoneStatus(value_3).then(function (arg1_5) {
        for (var value_4 = 0; value_4 < zonesArg.length; value_4++) {
          var value_5 = zonesArg[value_4];
          if (Array.isArray(value_5.roomids)) for (var value_6 = 0; value_6 < value_5.roomids.length; value_6++) {
            var mediainfo_2 = sift({
              id: value_5.roomids[value_6]
            }, arg1_5)[0].mediainfo;
            value_5.mediaInfo = mediainfo_2;
          }
        }
        req.locals.zones = zonesArg;
        arg3();
      });
    }
  }).catch(function (error_2) {
    arg3();
  });
}
function filterByZoneId(arg1_6, arg2_2) {
  if (!arg2_2) return arg1_6;
  if (!Array.isArray(arg1_6)) arg1_6 = [arg1_6];
  if (arg1_6.length == 0) return arg1_6;
  return sift({
    zoneid: Number(arg2_2)
  }, arg1_6);
}
function reqMediaZone(req_2, res, arg3_2) {
  var value_7 = null;
  var SUBSCRIPTIONCLIENT_2 = req_2.query.SUBSCRIPTIONCLIENT;
  if (SUBSCRIPTIONCLIENT_2) {
    var value_7 = ev.addSubscription({
      route: req_2.path,
      url: req_2.originalUrl
    });
    var subscriptionId_2 = value_7.initSubscription(req_2);
    value_7.addEvent({
      OnSystemEvent: "OnMediaZoneChanged"
    });
    value_7.addEvent({
      OnSystemEvent: "OnMediaZoneRemoved"
    });
    value_7.on("OnSystemEvent", function (arg1_7) {
      if (arg1_7.evtName == "OnMediaZoneChanged") {
        getZones().then(function (arg1_8) {
          value_7.emitToClient(filterByZoneId(arg1_8, arg3_2));
        });
      }
      if (arg1_7.evtName == "OnMediaZoneRemoved") {
        getZones().then(function (arg1_9) {
          value_7.emitToClient(filterByZoneId(arg1_9, arg3_2));
        });
      }
    });
    value_7.on("end", function () {});
    value_7.on("start", function () {
      value_7.emitToClient(filterByZoneId(req_2.locals.zones, arg3_2));
    });
    value_7.init(SUBSCRIPTIONCLIENT_2);
    res.send({
      subscriptionId: subscriptionId_2
    });
  } else {
    res.send(filterByZoneId(req_2.locals.zones, arg3_2));
  }
}
exports.getDashboard = function (arg1_10, arg2_3) {
  return new Promise(function (resolve_2, reject_2) {
    var value_8 = director.ItemTableIndexedByDevice[arg1_10];
    var value_9 = (((value_8.capabilities || ({})).UI || ({})).Dashboard || ({})).Dashboard || ({});
    if (value_8.proxy == "media_service") {
      var value_10 = director.onDataToUIWithTimeout(value_8.id, function (arg1_11) {
        if (arg1_11.iddevice != value_8.id) return;
        var value_11 = (arg1_11.data || ({})).EVENT || ({});
        if (value_11.NAVID == "broker" && value_11.NAME == "DashboardChanged") {
          resolve_2((value_11.ARGS || ({})).Items);
        }
        value_10({
          clear: true,
          removeListener: true
        });
      }, function (arg1_12) {
        reject_2({
          error: "Error getting msp dashboard (" + arg1_12.message + ")"
        });
      }, 10000);
      return director.sendDeviceCommandPromise(value_8.id, "GetDashboard", {
        NAVID: "broker",
        ROOMID: arg2_3
      }, true).then(function (arg1_13) {
        console.log("sent dashboard query");
      });
    }
  });
};
function fromBase64(arg1_14) {
  var value_12;
  value_12 = new Buffer(arg1_14, "base64");
  return value_12;
}
exports.enhanceMediaProxyData = function (arg1_15, arg2_4) {
  var mediainfo_3 = arg1_15.mediainfo;
  if (mediainfo_3.enhanced) return Promise.resolve();
  mediainfo_3.enhanced = true;
  var medSrcDev_2 = mediainfo_3.medSrcDev;
  var items = [Promise.resolve()];
  if (medSrcDev_2) {
    var value_13 = director.ItemTableIndexedByDevice[medSrcDev_2];
    if (mediainfo_3.img) {
      var value_14 = fromBase64(mediainfo_3.img).toString("ascii");
      var value_15 = url.parse(value_14);
      if (value_15 && value_15.protocol) {
        if (value_15.protocol.indexOf("http") == 0) {
          mediainfo_3.img = value_14;
        } else if (arg2_4 && value_15.protocol == "controller:") {
          var value_16 = filePM(Path.join("/images", value_15.pathname)).then(function (arg1_16) {
            mediainfo_3.img = arg1_16.fileData;
            return;
          });
          items.push(value_16);
        }
      }
    }
    if (value_13.proxy == "media_service") {
      var value_17 = exports.getDashboard(value_13.id, arg1_15.id).then(function (dashboardsArg) {
        mediainfo_3.dashboards = dashboardsArg;
        return mediainfo_3;
      });
      items.push(value_17);
    }
    return Promise.all(items);
  }
  return Promise.resolve();
};
exports.zoneStatus = function (arg1_17) {
  return itemsRoutes.siftAndParseVariables({
    $or: [{
      name: "CURRENT MEDIA INFO"
    }]
  }).then(function (arg1_18) {
    var items_2 = [];
    _.each(arg1_18, function (arg1_19) {
      items_2.push(arg1_19);
    });
    return items_2;
  }).then(function (arg1_20) {
    var value_18 = sift({
      variables: {
        $elemMatch: {
          "value.mediainfo": {
            $ne: ""
          }
        }
      }
    }, arg1_20);
    var items_3 = [];
    _.each(value_18, function (arg1_21) {
      var value_19 = {};
      value_19.name = arg1_21.name;
      value_19.id = arg1_21.id;
      value_19.roomHidden = arg1_21.roomHidden;
      value_19.mediainfo = arg1_21.variables[0].value.mediainfo;
      items_3.push(value_19);
    });
    return items_3;
  }).then(function (arg1_22) {
    return Promise.each(arg1_22, function (arg1_23) {
      return exports.enhanceMediaProxyData(arg1_23, arg1_17).then(function () {
        return arg1_22;
      });
    });
  });
};
function filePM(fileNameArg) {
  return new Promise(function (resolve_3, reject_3) {
    var value_20 = Path.join(config.get("mediaPath"), fileNameArg);
    fs.readFileAsync(value_20, {
      encoding: "base64"
    }).then(function (fileDataArg) {
      var value_21 = {};
      value_21.fileName = fileNameArg;
      value_21.fileData = fileDataArg;
      resolve_3(value_21);
    });
  });
}
exports.staticContentReq = function (req_3, res_2, arg3_3) {
  var value_22 = req_3.locals.fl || [];
  var value_23 = null;
  if (req_3.body && req_3.body.fileList) value_23 = req_3.body.fileList; else {
    try {
      value_23 = JSON.parse(req_3.query.FILELIST);
    } catch (error_3) {
      res_2.status(400).send({
        error: "Unable to parse filelist"
      });
    }
  }
  if (!Array.isArray(value_23)) {
    res_2.status(400).send({
      error: "Expected List of Files"
    });
    return;
  }
  Promise.map(value_23, function (arg1_24) {
    return filePM(arg1_24);
  }).then(function (arg1_25) {
    if (arg3_3) arg1_25 = sift(arg3_3, arg1_25);
    arg1_25 = _.compact(arg1_25);
    if (value_22 && Array.isArray(value_22) && value_22.length > 0) arg1_25 = rh.filterItems(arg1_25, value_22, false);
    res_2.send(arg1_25);
  }).catch(function (error_4) {
    res_2.status(400).send({
      error: error_4.message,
      stack: error_4.stack
    });
  });
};
function setupRoutes() {
  dashboardConvenience.registerDashboardTile({
    name: "ActiveMediaByRoom",
    desc: "Active Media by Room",
    params: {},
    handler: exports.zoneStatus
  });
  router.get("", currentZones, rh.requireAuth("/director-readonly"), function (req_4, res_3) {
    reqMediaZone(req_4, res_3);
  });
  router.get("/status", function (req_5, res_4) {
    exports.zoneStatus().then(function (arg1_26) {
      res_4.send(arg1_26);
    });
  });
  router.get("/:zoneId", currentZones, rh.requireAuth("/director-readonly"), function (req_6, res_5) {
    reqMediaZone(req_6, res_5, req_6.params.zoneId);
  });
  router.get("/html", rh.genericSubscription);
  function helper(req_7, arg2_5, arg3_4) {
    if (!req_7.locals) req_7.locals = {};
    var value_24 = false;
    _.each(req_7.locals.zones, function (arg1_27) {
      if (arg1_27.zoneid == Number(req_7.params.zoneId)) value_24 = true;
    });
    if (!value_24) {
      arg2_5.status(404).send({
        error: "zone id not found"
      });
      return;
    }
    arg3_4();
  }
  function helper_2(arg1_28, arg2_6, arg3_5) {
    if (!arg1_28.locals) arg1_28.locals = {};
    var derefValue = rh.getDerefValue("body.rooms", arg1_28, true);
    if (_.isEmpty(derefValue)) derefValue = [];
    if (derefValue && !Array.isArray(derefValue)) derefValue = [derefValue];
    var value_25 = Promise.map(derefValue, function (arg1_29) {
      if (!arg1_29) {
        return Promise.reject(new Error("Must supply a room."));
      }
      var value_26 = director.ItemTableIndexedByDevice[arg1_29];
      if (value_26 && value_26.typeName != "room") {
        return Promise.reject(new Error("Device ID " + arg1_29 + " is not a room type"));
      }
      return Promise.resolve(arg1_29);
    }).then(function (arg1_30) {
      var value_27 = arg1_30.join(",");
      console.log("Rooms:", value_27);
      arg1_28.locals.roomList = value_27;
      arg3_5();
    }).catch(function (error_5) {
      arg2_6.status(400).send({
        error: error_5.message
      });
    });
  }
  router.post("/:zoneId", currentZones, helper, helper_2, rh.requireAuth("/director-readonly"), function (req_8, res_6) {
    if (req_8.locals.roomList == "") {
      res_6.status(400).send({
        error: "must specify rooms list"
      });
      return;
    }
    director.sendManagerCommand({
      manager_command: "SendToZoneManager",
      command: "ADD_ROOMS",
      params: {
        MEDIAZONE_ID: req_8.params.zoneId,
        ROOM_IDS: req_8.locals.roomList
      },
      async: false
    }).then(function (arg1_31) {
      res_6.send({});
    }).catch(function (error_6) {
      res_6.status(400).send({
        error: error_6.message
      });
    });
  });
  router.delete("/", rh.requireAuth("/director-readonly"), function (req_9, res_7) {
    director.sendManagerCommand({
      manager_command: "SendToZoneManager",
      command: "ALL_ZONES_OFF",
      params: {},
      async: false
    }).then(function (arg1_32) {
      res_7.send({});
    }).catch(function (error_7) {
      res_7.status(400).send({
        error: error_7.message
      });
    });
  });
  router.delete("/:zoneId", currentZones, helper, helper_2, rh.requireAuth("/director-readonly"), function (req_10, res_8) {
    if (req_10.locals.roomList == "") {
      console.log("turning off whole zone");
      director.sendManagerCommand({
        manager_command: "SendToZoneManager",
        command: "OFF",
        params: {
          MEDIAZONE_ID: req_10.params.zoneId
        },
        async: false
      }).then(function (arg1_33) {
        res_8.send({});
      }).catch(function (error_8) {
        res_8.status(400).send({
          error: error_8.message
        });
      });
    } else {
      director.sendManagerCommand({
        manager_command: "SendToZoneManager",
        command: "REMOVE_ROOMS",
        params: {
          MEDIAZONE_ID: req_10.params.zoneId,
          ROOM_IDS: req_10.locals.roomList
        },
        async: false
      }).then(function (arg1_34) {
        res_8.send({});
      }).catch(function (error_9) {
        res_8.status(400).send({
          error: error_9.message
        });
      });
    }
  });
  router.get("/mediacontent", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_11, res_9) {
    exports.staticContentReq(req_11, res_9, req_11.locals.q);
  });
  router.put("/mediacontent", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_12, res_10) {
    exports.staticContentReq(req_12, res_10, req_12.locals.q);
  });
  router.get("/mediaContent/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
}
