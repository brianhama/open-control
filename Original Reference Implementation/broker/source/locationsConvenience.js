// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var ph = require("./programmingHelper.js");
var sift = require("sift");
var director = null;
var sysman = null;
var itemsRoutes = null;
var ev = null;
var logger = null;
var config = null;
var updateService = null;
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  itemsRoutes = require("./itemsRoutes");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  var roomsConvenience = require("./roomsConvenience.js");
  router.use("/rooms", roomsConvenience.init());
  initCategoryRoutes();
  director.on("bProjectParsedByBroker", cacheDevices);
  return router;
};
exports.locationRoutes = {
  sites: {
    q: {
      type: 2
    }
  },
  buildings: {
    q: {
      type: 3
    }
  },
  floors: {
    q: {
      type: 4
    }
  },
  rooms: {
    q: {
      type: 8
    }
  }
};
exports.locationCache = {};
function cacheDevices() {
  var value = {};
  exports.locationCache = {};
  _.each(exports.locationRoutes, function (arg1, arg2) {
    var value_2 = sift(arg1.q, director.ItemTable);
    exports.locationCache[arg2] = [];
    _.each(value_2, function (arg1_2) {
      if (typeof arg1_2.roomHidden == "undefined" || arg1_2.roomHidden == false) exports.locationCache[arg2].push(arg1_2.id);
    });
  });
}
function checkLocation(req, arg2_2, arg3) {
  if (!req.locals) req.locals = {};
  if (exports.locationRoutes[req.params.location]) {
    req.locals.thisLocationRoute = exports.locationRoutes[req.params.location];
  } else {
    arg2_2.status(400).send({
      error: "location type not supported"
    });
    return;
  }
  arg3();
}
function checkDeviceId(req_2, arg2_3, arg3_2) {
  if (!req_2.locals) req_2.locals = {};
  var id_2 = req_2.params.id;
  req_2.locals.deviceId = id_2;
  if (!Number.isNaN(Number(id_2))) {
    id_2 = Number(id_2);
    var value_3 = null;
    value_3 = director.ItemTableIndexedByDevice[id_2];
    if (!value_3) {
      arg2_3.status(404).send({
        error: "item not found"
      });
      return;
    }
    req_2.locals.projItem = value_3;
  } else arg3_2(new Error("not a valid id"));
  arg3_2();
}
function combineQand(leftQuery, rightQuery) {
  if (typeof leftQuery != "undefined" && typeof rightQuery != "undefined") return {
    $and: [leftQuery, rightQuery]
  }; else if (typeof leftQuery != "undefined") return leftQuery; else if (typeof rightQuery != "undefined") return rightQuery;
}
function initCategoryRoutes() {
  router.get("/", rh.parseQ, function (req_3, res, next) {
    var q_2 = req_3.locals.q;
    var value_4 = {
      type: {
        $in: [2, 3, 4, 8]
      }
    };
    q_2 = combineQand(q_2, value_4);
    itemsRoutes.getItemsReq(req_3, res, q_2, undefined);
  });
  router.get("/:location", rh.parseQ, checkLocation, function (req_4, res_2, next_2) {
    var q_3 = req_4.locals.q;
    if (req_4.locals.thisLocationRoute && req_4.locals.thisLocationRoute.q) {
      q_3 = combineQand(q_3, req_4.locals.thisLocationRoute.q);
    }
    itemsRoutes.getItemsReq(req_4, res_2, q_3, undefined);
  });
  router.get("/:location/:id([0-9]+)", rh.parseQ, checkLocation, checkDeviceId, function (req_5, res_3, next_3) {
    var q_4 = req_5.locals.q;
    if (req_5.locals.thisLocationRoute && req_5.locals.thisLocationRoute.q) {
      q_4 = combineQand(q_4, req_5.locals.thisLocationRoute.q);
    }
    itemsRoutes.getItemsReq(req_5, res_3, req_5.locals.thisLocationRoute.q, req_5.locals.deviceId);
  });
}
