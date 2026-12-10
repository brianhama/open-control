// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var Promise = require("bluebird");
var _ = require("lodash");
var rh = require("./routeHelper.js");
var ev = require("./eventSubscriptions");
var EventEmitter = require("events").EventEmitter;
var debug = require("debug");
const log = debug("navigatorCache");
const {performance} = require("perf_hooks");
exports.navigatorCache = function (arg1) {
  var EventEmitter_2 = new EventEmitter();
  EventEmitter_2.cache = null;
  EventEmitter_2.cachePromise = null;
  EventEmitter_2.cachePromiseInProgress = false;
  EventEmitter_2.cacheName = arg1.cacheName || "navigator cache";
  EventEmitter_2.objectLabel = arg1.objectLabel || "navigatorCache";
  EventEmitter_2.routeCacheKeys = {};
  EventEmitter_2.cacheFunction = arg1.cacheFunction || Promise.resolve;
  EventEmitter_2.getCache = function () {
    var value = Promise.resolve();
    if (EventEmitter_2.cachePromise == null) value = EventEmitter_2.loadCache();
    if (EventEmitter_2.cachePromiseInProgress) return value.then(EventEmitter_2.cachePromise).then(function () {
      return EventEmitter_2.cache;
    }); else return value.then(function () {
      return EventEmitter_2.cache;
    });
  };
  EventEmitter_2.loadCache = function () {
    if (EventEmitter_2.cachePromiseInProgress) return;
    EventEmitter_2.cachePromiseInProgress = true;
    performance.mark(EventEmitter_2.cacheName + "-begin");
    EventEmitter_2.cachePromise = EventEmitter_2.cacheFunction().then(function (cacheArg) {
      performance.mark(EventEmitter_2.cacheName + "-end");
      performance.measure(EventEmitter_2.cacheName, EventEmitter_2.cacheName + "-begin", EventEmitter_2.cacheName + "-end");
      EventEmitter_2.cache = cacheArg;
      EventEmitter_2.emit("CacheChanged");
    }).catch(function (error_2) {
      performance.mark(EventEmitter_2.cacheName + "-end");
      performance.measure(EventEmitter_2.cacheName, EventEmitter_2.cacheName + "-begin", EventEmitter_2.cacheName + "-end");
      log("Error in ", EventEmitter_2.cacheName, ": ", error_2.message);
      EventEmitter_2.cache = null;
      EventEmitter_2.cachePromise = null;
      throw error_2;
    }).finally(function () {
      EventEmitter_2.cachePromiseInProgress = false;
    });
    return EventEmitter_2.cachePromise;
  };
  EventEmitter_2.flushCache = function () {
    EventEmitter_2.cachePromise = null;
    EventEmitter_2.cachePromiseInProgress = false;
    if (Object.keys(EventEmitter_2.routeCacheKeys).length > 0) EventEmitter_2.loadCache();
  };
  EventEmitter_2.setupRoutes = function (arg1_2, arg2) {
    arg1_2.get(arg2, rh.parseQ, rh.requireAuth("/director-readonly"), function (req_2, res_2) {
      var value_2 = null;
      var SUBSCRIPTIONCLIENT_2 = req_2.query.SUBSCRIPTIONCLIENT;
      var value_3 = rh.stringToBoolean(req_2.query.SUBSCRIBETOCHANGESONLY);
      var fl_2 = req_2.locals.fl;
      var value_4 = arg2 + JSON.stringify(req_2.locals.q) + JSON.stringify(fl_2);
      var value_5 = false;
      if (SUBSCRIPTIONCLIENT_2) {
        var items = [];
        value_2 = ev.addSubscription({
          route: req_2.path,
          url: req_2.originalUrl
        });
        var subscriptionId_2 = value_2.initSubscription(req_2);
        var callback = function (arg1_3) {
          value_2.emitToClient(arg1_3);
        };
        if (!EventEmitter_2.routeCacheKeys[value_4]) {
          var callback_2 = function () {
            EventEmitter_2.getCache().then(function (arg1_4) {
              setImmediate(function () {
                if (req_2.locals.q) {
                  arg1_4 = rh.loadQ(req_2.locals.q, arg1_4);
                }
                items = _.cloneDeep(arg1_4);
                var arg1_4_2 = arg1_4;
                if (fl_2 && Array.isArray(fl_2) && fl_2.length > 0) {
                  arg1_4_2 = rh.filterItems(arg1_4_2, fl_2, false);
                }
                var value_6 = {};
                value_6[EventEmitter_2.objectLabel] = arg1_4_2;
                EventEmitter_2.routeCacheKeys[value_4].status = "established";
                EventEmitter_2.routeCacheKeys[value_4].curOutput = value_6;
                EventEmitter_2.routeCacheKeys[value_4].cacheCallback = callback_2;
                EventEmitter_2.emit(value_4, value_6);
              });
            });
          };
          var callback_3 = function () {
            EventEmitter_2.getCache().then(function (arg1_5) {
              var arg1_5_2 = arg1_5;
              if (req_2.locals.q) {
                arg1_5_2 = rh.loadQ(req_2.locals.q, arg1_5);
              }
              var arg1_5_2_2 = arg1_5_2;
              items = _.cloneDeep(arg1_5_2);
              if (fl_2 && Array.isArray(fl_2) && fl_2.length > 0) arg1_5_2_2 = rh.filterItems(arg1_5_2_2, fl_2, false);
              var value_7 = {};
              value_7[EventEmitter_2.objectLabel] = arg1_5_2_2;
              log("Emitting initial entry for " + EventEmitter_2.cacheName);
              EventEmitter_2.emit(value_4, value_7);
              EventEmitter_2.on(value_4, callback);
              EventEmitter_2.routeCacheKeys[value_4].status = "established";
              EventEmitter_2.routeCacheKeys[value_4].curOutput = value_7;
              EventEmitter_2.routeCacheKeys[value_4].cacheCallback = callback_2;
              EventEmitter_2.on("CacheChanged", callback_2);
            });
          };
          EventEmitter_2.routeCacheKeys[value_4] = {
            status: "starting",
            clients: {},
            cacheCallback: callback_2
          };
          callback_3();
        } else {
          log("Emitting cached entry for " + EventEmitter_2.cacheName);
          EventEmitter_2.on(value_4, callback);
        }
        value_2.on("start", function () {
          if (!EventEmitter_2.routeCacheKeys[value_4]) {
            return;
          }
          EventEmitter_2.routeCacheKeys[value_4].clients[SUBSCRIPTIONCLIENT_2 + ":" + subscriptionId_2] = true;
          value_2.emitToClient({
            status: "started"
          });
          if (EventEmitter_2.routeCacheKeys[value_4].status == "established") {
            value_2.emitToClient(EventEmitter_2.routeCacheKeys[value_4].curOutput);
          } else {
            EventEmitter_2.once(value_4, function (arg1_6) {
              value_2.emitToClient(arg1_6);
            });
          }
        });
        value_2.on("end", function () {
          if (!EventEmitter_2.routeCacheKeys[value_4]) {} else {
            delete EventEmitter_2.routeCacheKeys[value_4].clients[SUBSCRIPTIONCLIENT_2 + ":" + subscriptionId_2];
            EventEmitter_2.removeListener(value_4, callback);
            if (Object.keys(EventEmitter_2.routeCacheKeys[value_4].clients).length == 0) {
              if (EventEmitter_2.routeCacheKeys[value_4].cacheCallback) EventEmitter_2.removeListener("CacheChanged", EventEmitter_2.routeCacheKeys[value_4].cacheCallback);
              delete EventEmitter_2.routeCacheKeys[value_4];
            }
          }
        });
        req_2.once("abort", function () {
          delete EventEmitter_2.routeCacheKeys[value_4].clients[SUBSCRIPTIONCLIENT_2 + ":" + subscriptionId_2];
          if (Object.keys(EventEmitter_2.routeCacheKeys[value_4].clients).length == 0) {
            if (EventEmitter_2.routeCacheKeys[value_4].cacheCallback) EventEmitter_2.removeListener("CacheChanged", EventEmitter_2.routeCacheKeys[value_4].cacheCallback);
            delete EventEmitter_2.routeCacheKeys[value_4];
          }
        });
        value_2.init(SUBSCRIPTIONCLIENT_2);
        res_2.send({
          subscriptionId: subscriptionId_2
        });
      } else {
        EventEmitter_2.getCache().then(function (arg1_7) {
          if (req_2.locals.q) {
            arg1_7 = rh.loadQ(req_2.locals.q, arg1_7);
          }
          var arg1_7_2 = arg1_7;
          if (fl_2 && Array.isArray(fl_2) && fl_2.length > 0) arg1_7_2 = rh.filterItems(arg1_7, fl_2, false);
          var value_8 = {};
          value_8[EventEmitter_2.objectLabel] = arg1_7_2;
          res_2.send(value_8);
        }).catch(function (error_3) {
          res_2.status(400).send({
            error: error_3.message
          });
        });
      }
    });
    arg1_2.get(arg2 + "/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  };
  return EventEmitter_2;
};
exports.passThroughCache = function (arg1_8) {
  var EventEmitter_3 = new EventEmitter();
  EventEmitter_3.cache = null;
  EventEmitter_3.cacheName = arg1_8.cacheName || "passthrough cache";
  EventEmitter_3.objectLabel = arg1_8.objectLabel || "passthroughCache";
  EventEmitter_3.routeCacheKeys = {};
  EventEmitter_3.start = function (arg1_9) {
    var req_3 = arg1_9.req;
    var res_3 = arg1_9.res;
    var cacheKey_2 = arg1_9.cacheKey;
    var setupRouteListeners_2 = arg1_9.setupRouteListeners;
    var initCallback_2 = arg1_9.initCallback;
    var value_9 = null;
    var SUBSCRIPTIONCLIENT_3 = req_3.query.SUBSCRIPTIONCLIENT;
    if (SUBSCRIPTIONCLIENT_3) {
      value_9 = ev.addSubscription({
        route: req_3.path,
        url: req_3.originalUrl
      });
      var subscriptionId_3 = value_9.initSubscription(req_3);
      var callback_4 = function (arg1_10) {
        setImmediate(function () {
          value_9.emitToClient(arg1_10);
        });
      };
      if (!EventEmitter_3.routeCacheKeys[cacheKey_2]) {
        var callback_5 = function (arg1_11) {
          setImmediate(function () {
            EventEmitter_3.emit(cacheKey_2, arg1_11);
          });
        };
        var callback_6 = function () {};
        if (typeof setupRouteListeners_2 == "function") {
          callback_6 = setupRouteListeners_2(callback_5);
        }
        EventEmitter_3.routeCacheKeys[cacheKey_2] = {
          status: "starting",
          clients: {},
          cacheCallback: callback_5,
          initCallback: initCallback_2,
          teardownRouteListeners: callback_6
        };
      }
      EventEmitter_3.setMaxListeners(1000);
      EventEmitter_3.on(cacheKey_2, callback_4);
      value_9.on("start", function () {
        if (!EventEmitter_3.routeCacheKeys[cacheKey_2]) {
          return;
        }
        EventEmitter_3.routeCacheKeys[cacheKey_2].clients[SUBSCRIPTIONCLIENT_3 + ":" + subscriptionId_3] = true;
        EventEmitter_3.routeCacheKeys[cacheKey_2].status = "established";
        if (EventEmitter_3.routeCacheKeys[cacheKey_2].initCallback) {
          EventEmitter_3.routeCacheKeys[cacheKey_2].initCallback(callback_4);
        }
      });
      value_9.on("end", function () {
        if (!EventEmitter_3.routeCacheKeys[cacheKey_2]) {
          log("This shouldn't happen.");
        } else {
          log("removing " + SUBSCRIPTIONCLIENT_3 + ":" + subscriptionId_3);
          delete EventEmitter_3.routeCacheKeys[cacheKey_2].clients[SUBSCRIPTIONCLIENT_3 + ":" + subscriptionId_3];
          EventEmitter_3.removeListener(cacheKey_2, callback_4);
          if (Object.keys(EventEmitter_3.routeCacheKeys[cacheKey_2].clients).length == 0) {
            var teardownRouteListeners_2 = EventEmitter_3.routeCacheKeys[cacheKey_2].teardownRouteListeners;
            delete EventEmitter_3.routeCacheKeys[cacheKey_2];
            if (teardownRouteListeners_2 && typeof teardownRouteListeners_2 == "function") teardownRouteListeners_2();
          } else {
            log("pass through cache still subscribed to (ending " + SUBSCRIPTIONCLIENT_3 + ":" + subscriptionId_3 + ")  keeping.");
          }
        }
      });
      req_3.once("abort", function () {
        EventEmitter_3.removeListener(cacheKey_2, callback_4);
        delete EventEmitter_3.routeCacheKeys[cacheKey_2].clients[SUBSCRIPTIONCLIENT_3 + ":" + subscriptionId_3];
        if (Object.keys(EventEmitter_3.routeCacheKeys[cacheKey_2].clients).length == 0) {
          if (EventEmitter_3.routeCacheKeys[cacheKey_2].cacheCallback) EventEmitter_3.removeListener("CacheChanged", EventEmitter_3.routeCacheKeys[cacheKey_2].cacheCallback);
          delete EventEmitter_3.routeCacheKeys[cacheKey_2];
        }
      });
      value_9.init(SUBSCRIPTIONCLIENT_3);
      res_3.send({
        subscriptionId: subscriptionId_3
      });
    } else {
      res_3.send();
    }
  };
  return EventEmitter_3;
};
