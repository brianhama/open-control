// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var _ = require("lodash");
var rh = require("./routeHelper.js");
var sift = require("sift");
var Promise = require("bluebird");
var dsdc;
var director = null;
var sysman = null;
var itemsRoutes = null;
var ev = null;
var logger = null;
var config = null;
var router = require("express").Router();
var NodeCache = require("node-cache");
var tilecache = new NodeCache();
exports.tileList = [];
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  itemsRoutes = require("./itemsRoutes");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  setupRoutes();
  if (!dsdc) dsdc = Promise.promisify(director.sendDeviceCommand);
  return router;
};
function getTile(arg1) {
  var value = sift({
    name: arg1
  }, exports.tileList);
  if (value && Array.isArray(value)) {
    return Promise.resolve(value[0]);
  } else return Promise.reject(new Error("Unable to find dashboard tile."));
}
exports.registerDashboardTile = function (arg1_2) {
  exports.tileList.push(arg1_2);
};
exports.getTileList = function () {
  return exports.tileList;
};
function getTileData(arg1_3) {
  var items = [];
  return Promise.each(arg1_3, function (req) {
    var name_2 = req.name;
    var value_2 = false;
    return getTile(req.name).then(function (arg1_4) {
      if (typeof arg1_4 == "undefined") return null;
      var value_3 = req.params || ({});
      name_2 += JSON.stringify(value_3);
      var value_4 = tilecache.get(name_2);
      if (value_4) {
        value_2 = true;
        return value_4;
      } else {
        return arg1_4.handler(value_3);
      }
    }).catch(function (error_2) {
      logger.info("Error getting tile:", error_2);
    }).then(function (arg1_5) {
      if (!value_2) tilecache.set(name_2, arg1_5, 5);
      items.push({
        tileName: req.name,
        tileData: arg1_5
      });
    });
  }).then(function () {
    return items;
  });
}
function tileChanges(arg1_6, arg2) {
  var value_5 = rh.compareObjects(arg1_6, arg2);
  return value_5;
}
function setupRoutes() {
  router.get("/", rh.requireAuth("/director-readonly"), function (req_2, res) {
    function helper() {
      this.name = "ReturnUsageError";
    }
    util.inherits(helper, Error);
    var items_2 = [];
    var value_6 = null;
    new Promise(function (resolve_2, reject_2) {
      var optionalQueryParam = rh.getOptionalQueryParam(req_2.query.TILES, null);
      if (optionalQueryParam) {
        optionalQueryParam = JSON.parse(optionalQueryParam);
        resolve_2(optionalQueryParam);
      } else {
        reject_2(new helper());
      }
    }).then(function (value_6Arg) {
      value_6 = value_6Arg;
      return getTileData(value_6);
    }).then(function (items_2Arg) {
      var SUBSCRIPTIONCLIENT_2 = req_2.query.SUBSCRIPTIONCLIENT;
      var value_7 = null;
      function helper_2() {
        value_7 = setTimeout(function () {
          getTileData(value_6).then(function (arg1_7) {
            var value_8 = tileChanges(items_2, arg1_7);
            items_2 = _.cloneDeep(arg1_7);
            if (value_8.length > 0) {
              subscription.emitToClient(value_8);
            }
            helper_2();
          });
        }, 5100);
      }
      if (SUBSCRIPTIONCLIENT_2) {
        var subscription = ev.addSubscription({
          route: req_2.baseUrl + req_2.path,
          url: req_2.originalUrl
        });
        var subscriptionId_2 = subscription.initSubscription(req_2);
        subscription.on("end", function () {
          clearTimeout(value_7);
        });
        subscription.on("start", function () {
          items_2 = items_2Arg;
          subscription.emitToClient(items_2Arg);
          helper_2();
        });
        subscription.init(SUBSCRIPTIONCLIENT_2);
        res.send({
          subscriptionId: subscriptionId_2
        });
      } else res.send(items_2Arg);
    }).catch(helper, function (error_3) {
      res.send(_.map(exports.tileList, _.partialRight(_.pick, "name", "desc", "params")));
    }).catch(function (error_4) {
      res.status(400).send({
        error: error_4.message
      });
    });
  });
  router.get("/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
}
