// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var request = require("request");
var rh = require("./routeHelper.js");
var _ = require("lodash");
var Promise = require("bluebird");
var sift = require("sift");
var NodeCache = require("node-cache");
var director = null;
var sysman = null;
var itemsRoutes = null;
var ev = null;
var logger = null;
var config = null;
var updateService = null;
var dsdc;
exports.categoryRoutes = require("express").Router();
exports.categoryDeviceRoutes = require("express").Router();
var navigatorReqCache = new NodeCache({
  useClones: false,
  stdTTL: 60,
  checkperiod: 10
});
navigatorReqCache.on("expired", function (arg1, arg2) {
  logger.info("Navigator cameras cached key expired: ", arg1);
});
exports.init = function (arg1_2, arg2_2, arg3, arg4, arg5, arg6) {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  director.on("OnPIP", function () {
    logger.info("Refresh Navigators.  Flushing navigator cameras cache.");
    navigatorReqCache.flushAll();
  });
  director.on("bProjectLoaded", function () {
    logger.info("Project Loaded.  Flushing navigator cameras cache.");
    navigatorReqCache.flushAll();
  });
};
var navCache = require("./navigatorCache.js");
var navigatorCameraPassThroughCache = navCache.passThroughCache({
  cacheName: "navigatorCameraPassThroughCache"
});
function getCacheForKey(arg1_3, arg2_3, arg3_2, arg4_2) {
  return new Promise(function (resolve_2, reject) {
    const value_3 = navigatorReqCache.get(arg1_3);
    if (!value_3) {
      var value = {};
      var value_2 = Promise.map(arg2_3, function (arg1_4) {
        return dsdc(arg1_4.id, "GET_PROPERTIES", {}).then(function (arg1_5) {
          var camera_properties_2 = rh.parser.toJson(arg1_5, {
            sanitize: false,
            object: true,
            coerce: true,
            coerceexcepttags: ["password", "username"]
          }).c4soap.camera_properties;
          if (camera_properties_2) value[arg1_4.id] = camera_properties_2;
        }).then(function () {
          if (value[arg1_4.id]) {
            return dsdc(arg1_4.id, "GET_SNAPSHOT_QUERY_STRING", {
              SIZE_X: arg3_2,
              SIZE_Y: arg4_2
            }).then(function (arg1_6) {
              var snapshot_query_string_2 = rh.parser.toJson(arg1_6, {
                sanitize: false,
                object: true,
                coerce: true,
                coerceexcepttags: ["password", "username"]
              }).c4soap.snapshot_query_string;
              value[arg1_4.id].snapshot_query_string = snapshot_query_string_2;
            });
          }
        });
      }).then(function () {
        var items = [];
        for (var value_4 = 0; value_4 < Object.keys(value).length; value_4++) {
          var value_5 = Object.keys(value)[value_4];
          var value_6 = value[Object.keys(value)[value_4]];
          value_6.id = Number(value_5);
          items.push(value_6);
        }
        ;
        return Promise.resolve(items);
      });
      navigatorReqCache.set(arg1_3, value_2, function (arg1_7, arg2_4) {
        logger.info("added ", arg1_3, " to navigator cameras cache.");
      });
      value_2.then(function (arg1_8) {
        resolve_2(arg1_8);
      });
    } else {
      value_3.then(function (arg1_9) {
        logger.info("navigator cameras cache hit ", arg1_3);
        resolve_2(arg1_9);
      });
    }
  });
}
exports.categoryRoutes.get("/navigator", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_2, res_2) {
  var q_2 = req_2.locals.thisProxyRoute.q;
  var value_7 = req_2.query.SIZE_X || 320;
  var value_8 = req_2.query.SIZE_Y || 200;
  var value_9 = sift(q_2, director.ItemTable);
  var items_2 = value_9.map(arg1_10 => arg1_10.id);
  var value_10 = JSON.stringify(q_2) + "/" + value_7 + ":" + value_8;
  var SUBSCRIPTIONCLIENT_2 = req_2.query.SUBSCRIPTIONCLIENT;
  if (!dsdc) dsdc = Promise.promisify(director.sendDeviceCommand);
  if (SUBSCRIPTIONCLIENT_2) {
    var value_11;
    var value_12;
    navigatorCameraPassThroughCache.start({
      cacheKey: value_10,
      req: req_2,
      res: res_2,
      setupRouteListeners: function (arg1_11) {
        function helper() {
          navigatorReqCache.flushAll();
          getCacheForKey(value_10, value_9, value_7, value_8).then(function (arg1_12) {
            arg1_11(arg1_12);
          });
        }
        var value_13 = _.throttle(helper, 2000, {
          leading: false,
          trailing: true
        });
        value_11 = function (arg1_13) {
          if (arg1_13 && arg1_13.data && (arg1_13.data.setup_changed || arg1_13.data.address_changed || arg1_13.data.http_port_changed || arg1_13.data.https_port_changed || arg1_13.data.rtsp_port_changed)) {
            value_13();
          }
        };
        var callback = function () {
          let value_15 = sift(q_2, director.ItemTable);
          let items_3 = value_15.map(arg1_14 => arg1_14.id);
          if (JSON.stringify(items_3) != JSON.stringify(items_2)) {
            for (let value_16 of items_2) {
              director.removeOnDataToUIListener(value_16, value_11);
            }
            items_2 = items_3;
            value_9 = value_15;
            for (let value_17 of items_2) {
              director.onDataToUI(value_17, value_11);
            }
            helper();
          }
        };
        value_12 = _.throttle(callback, 10000, {
          leading: false,
          trailing: true
        });
        director.on("bOnItemAdded", value_12);
        director.on("OnItemRemoved", value_12);
        for (let value_14 of items_2) {
          director.onDataToUI(value_14, value_11);
        }
        var callback_2 = function () {
          if (value_11) {
            for (let value_18 of items_2) {
              director.removeOnDataToUIListener(value_18, value_11);
            }
          }
          if (value_12) {
            director.removeListener("bOnItemAdded", value_12);
          }
        };
        return callback_2;
      },
      initCallback: function (arg1_15) {
        getCacheForKey(value_10, value_9, value_7, value_8).then(function (arg1_16) {
          arg1_15(arg1_16);
        });
      }
    });
  } else {
    getCacheForKey(value_10, value_9, value_7, value_8).then(function (arg1_17) {
      res_2.send(arg1_17);
    });
  }
});
exports.categoryRoutes.get("/navigator/html", rh.parseQ, rh.requireAuth("/director-readonly"), rh.genericSubscription);
