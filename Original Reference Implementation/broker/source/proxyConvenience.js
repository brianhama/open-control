// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var ph = require("./programmingHelper.js");
var sift = require("sift");
var queueAndThrottle = require("./queueAndThrottle.js");
var Promise = require("bluebird");
var dsdc;
var director = null;
var sysman = null;
var itemsRoutes = null;
var ev = null;
var logger = null;
var config = null;
var bindingManager = null;
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  itemsRoutes = require("./itemsRoutes");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  bindingManager = require("./bindingManager.js");
  if (!dsdc) dsdc = Promise.promisify(director.sendDeviceCommand);
  exports.proxyRoutes = {
    controllers: {
      customRoutes: "./controllersConvenience.js"
    },
    comfort: {
      customRoutes: "./thermostatsConvenience.js"
    },
    lights: {
      customRoutes: "./lightsConvenience.js"
    },
    security: {
      customRoutes: "./securityConvenience.js"
    },
    cameras: {
      customRoutes: "./camerasConvenience.js"
    },
    sensors: {
      customRoutes: "./sensorConvenience.js"
    },
    locks: {
      customRoutes: "./locksConvenience.js"
    },
    audio_video: {
      customRoutes: "./audiovideoConvenience.js"
    }
  };
  _.each(config.categories.MapByCategory, function (arg1, arg2) {
    if (!exports.proxyRoutes[arg2]) exports.proxyRoutes[arg2] = {};
    exports.proxyRoutes[arg2].q = {
      type: 7,
      categories: {
        $in: arg2
      }
    };
  });
  exports.proxyRoutes.thermostats = exports.proxyRoutes.comfort;
  exports.proxyRoutes.motors = exports.proxyRoutes.motorization;
  exports.proxyRoutes.blinds = exports.proxyRoutes.blinds_shades;
  exports.proxyRoutes.pools = exports.proxyRoutes.pool_and_spa;
  initCustomRoutes();
  initProxyRoutes();
  director.on("bOnItemAdded", function () {
    cacheDevices.timeoutCache();
  });
  director.on("OnItemRemoved", function () {
    cacheDevices.timeoutCache();
  });
  return router;
};
function updateProxyCache() {
  var value = {};
  var value_2 = {};
  var items = [];
  var items_2 = [];
  _.each(exports.proxyRoutes, function (arg1_2, arg2_2) {
    var value_6 = sift(arg1_2.q, director.ItemTable);
    value[arg2_2] = [];
    _.each(value_6, function (arg1_3, arg2_3) {
      value[arg2_2].push(arg1_3.id);
      if (arg1_3.id != arg1_3.protocolId) value[arg2_2].push(arg1_3.protocolId);
      if (!value_2[arg1_3.id]) value_2[arg1_3.id] = [arg2_2]; else if (value_2[arg1_3.id].indexOf(arg2_2) == -1) value_2[arg1_3.id].push(arg2_2);
      if (arg1_3.id != arg1_3.protocolId) {
        if (!value_2[arg1_3.protocolId]) value_2[arg1_3.protocolId] = [arg2_2]; else if (value_2[arg1_3.protocolId].indexOf(arg2_2) == -1) value_2[arg1_3.protocolId].push(arg2_2);
      }
    });
    var value_7 = _.union(items_2, value_6);
    items_2 = value_7;
  });
  var value_3 = sift({
    type: 7,
    id: {
      $nin: _.map(items_2, "id")
    }
  }, director.ItemTable);
  for (var value_4 = 0; value_4 < value_3.length; value_4++) {
    var value_5 = value_3[value_4];
    if (value_5 && value_5.proxy) {
      if (!value[value_5.proxy]) value[value_5.proxy] = [];
      value[value_5.proxy].push(value_5.id);
    }
  }
  items = [];
  _.each(value, function (arg1_4, arg2_4) {
    if (exports.proxyRoutes[arg2_4] && exports.proxyRoutes[arg2_4].hidden) {} else if (arg1_4.length > 0) {
      items.push(arg2_4);
    }
  });
  return Promise.resolve({
    proxyCache: value,
    revProxyCache: value_2,
    proxyList: items
  });
}
var cacheDevices;
exports.cacheDevices = cacheDevices = queueAndThrottle.cache({
  cachedFunction: updateProxyCache,
  cacheTimeout: -1,
  cacheName: "updateProxyCache"
});
function initCustomRoutes() {
  _.each(exports.proxyRoutes, function (arg1_5, categoryArg) {
    if (arg1_5.customRoutes) {
      logger.info("Initializing customProxy route ", categoryArg);
      try {
        var value_8 = require(arg1_5.customRoutes);
        value_8.init(director, itemsRoutes, sysman, ev, logger, config, arg1_5.q);
        exports.proxyRoutes[categoryArg].router = value_8;
        var callback = function (arg1_6, arg2_5, arg3) {
          if (!arg1_6.locals) arg1_6.locals = {};
          arg1_6.locals.thisProxyRoute = exports.proxyRoutes[categoryArg];
          arg1_6.locals.category = categoryArg;
          arg3();
        };
        router.use("/" + categoryArg, callback, value_8.categoryRoutes);
        router.use("/" + categoryArg + "/:id([0-9]+)", callback, checkDeviceId, value_8.categoryDeviceRoutes);
      } catch (error_2) {
        logger.error("Error initializing customProxy route code for " + categoryArg + ": ", error_2.message);
      }
    }
  });
}
function checkProxyCache(arg1_7, arg2_6, arg3_2) {
  cacheDevices.enqueue().then(function (cacheArg) {
    if (!arg1_7.locals) {
      arg1_7.locals = {};
    }
    arg1_7.locals.cache = cacheArg;
    arg3_2();
  });
}
function checkCategory(req, arg2_7, arg3_3) {
  cacheDevices.enqueue().then(function (cacheArg_2) {
    if (!req.locals) {
      req.locals = {};
    }
    req.locals.cache = cacheArg_2;
    if (cacheArg_2.proxyCache[req.params.category] && typeof exports.proxyRoutes[req.params.category] == "undefined") {
      req.locals.thisProxyRoute = "custom";
    } else if (exports.proxyRoutes[req.params.category]) {
      req.locals.thisProxyRoute = exports.proxyRoutes[req.params.category];
    }
    if (cacheArg_2.proxyList.indexOf(req.params.category) == -1) {
      arg2_7.status(404).send({
        error: "Invalid category"
      });
      return;
    }
    req.locals.category = req.params.category;
    arg3_3();
  });
}
function checkDeviceId(req_2, res, arg3_4) {
  if (!req_2.locals) req_2.locals = {};
  var number = Number(req_2.params.id);
  req_2.locals.deviceId = number;
  cacheDevices.enqueue().then(function (arg1_8) {
    if (!Number.isNaN(Number(number))) {
      number = Number(number);
      var value_9 = null;
      value_9 = director.ItemTableIndexedByDevice[number];
      if (!value_9) {
        res.status(404).send({
          error: "item not found"
        });
        return;
      }
      if (req_2.locals.thisProxyRoute == "custom") {
        if (arg1_8.proxyCache[req_2.params.category].indexOf(number) == -1) {
          res.send({
            error: "Item " + number + " not a member of " + req_2.locals.category
          });
          return;
        }
      } else if (!arg1_8.revProxyCache[req_2.locals.deviceId]) {
        res.send({
          error: "Item " + number + " not a member of " + req_2.locals.category
        });
        return;
      } else if (arg1_8.revProxyCache[req_2.locals.deviceId] && arg1_8.revProxyCache[req_2.locals.deviceId].indexOf(req_2.locals.category) == -1) {
        res.send({
          error: "Item " + number + " not a member of " + req_2.locals.category
        });
        return;
      }
      req_2.locals.projItem = value_9;
    } else {
      arg3_4(new Error("not a valid id"));
    }
    var q_2 = req_2.locals.q;
    if (req_2.locals.thisProxyRoute && req_2.locals.thisProxyRoute.q) {
      q_2 = rh.combineQand(q_2, req_2.locals.thisProxyRoute.q);
    }
    req_2.locals.q = q_2;
    arg3_4();
  });
}
function initProxyRoutes() {
  router.get("/", rh.parseQ, checkProxyCache, function (req_3, res_2) {
    res_2.send(req_3.locals.cache.proxyList);
  });
  router.get("/network", rh.parseQ, function (req_4, res_3) {
    itemsRoutes.getNetwork(req_4, res_3, req_4.locals.q, undefined);
  });
  router.get("/:category", rh.parseQ, checkCategory, function (req_5, res_4) {
    var q_3 = req_5.locals.q;
    q_3 = rh.combineQand(q_3, {
      id: {
        $in: req_5.locals.cache.proxyCache[req_5.params.category]
      }
    });
    itemsRoutes.getItemsReq(req_5, res_4, q_3, undefined);
  });
  router.get("/:category/variables", checkCategory, rh.parseQ, function (req_6, res_5, next) {
    var value_10 = {
      id: {
        $in: req_6.locals.cache.proxyCache[req_6.params.category]
      }
    };
    itemsRoutes.itemVariablesReq(req_6, res_5, value_10, undefined);
  });
  router.get("/:category/bindings", checkCategory, rh.parseQ, function (req_7, res_6, next_2) {
    req_7.locals.q = rh.combineQand(req_7.locals.q, {
      id: {
        $in: req_7.locals.cache.proxyCache[req_7.params.category]
      }
    });
    next_2();
  }, bindingManager.avBindingReq);
  router.get("/:category/events", rh.requireAuth("/director-readonly"), checkCategory, rh.parseQ, function (req_8, res_7) {
    var q_4 = req_8.locals.q;
    q_4 = rh.combineQand(q_4, {
      id: {
        $in: req_8.locals.cache.proxyCache[req_8.params.category]
      }
    });
    ph.getEventsReq(req_8, res_7, q_4);
  });
  router.get("/:category/commands", rh.requireAuth("/director-readonly"), checkCategory, rh.parseQ, function (req_9, res_8) {
    var q_5 = req_9.locals.q;
    q_5 = rh.combineQand(q_5, {
      id: {
        $in: req_9.locals.cache.proxyCache[req_9.params.category]
      }
    });
    ph.getItemCommandsReq(req_9, res_8, q_5);
  });
  router.get("/:category/conditionals", rh.requireAuth("/director-readonly"), checkCategory, rh.parseQ, function (req_10, res_9) {
    var q_6 = req_10.locals.q;
    q_6 = rh.combineQand(q_6, {
      id: {
        $in: req_10.locals.cache.proxyCache[req_10.params.category]
      }
    });
    ph.getConditionalsReq(req_10, res_9, q_6);
  });
  router.get("/:category/loops", rh.requireAuth("/director-readonly"), checkCategory, rh.parseQ, function (req_11, res_10) {
    var q_7 = req_11.locals.q;
    q_7 = rh.combineQand(q_7, {
      id: {
        $in: req_11.locals.cache.proxyCache[req_11.params.category]
      }
    });
    ph.getLoopsReq(req_11, res_10, q_7);
  });
  router.get("/:category/:id([0-9]+)", rh.parseQ, checkCategory, director.checkDeviceId, rh.requireAuth("/director-readonly"), function (req_12, res_11, next_3) {
    itemsRoutes.getItemsReq(req_12, res_11, req_12.locals.q, req_12.locals.deviceId);
  });
  router.get("/:category/:id([0-9]+)/variables", checkCategory, director.checkDeviceId, rh.parseQ, rh.requireAuth("/director-readonly"), function (req_13, res_12, next_4) {
    itemsRoutes.itemVariablesReq(req_13, res_12, undefined, req_13.locals.deviceId);
  });
  router.get("/:category/:id([0-9]+)/variables/html", checkCategory, director.checkDeviceId, rh.parseQ, rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/:category/:id([0-9]+)/network", rh.parseQ, checkCategory, director.checkDeviceId, rh.requireAuth("/director-readonly"), function (req_14, res_13) {
    itemsRoutes.getNetwork(req_14, res_13, req_14.locals.q, req_14.params.id);
  });
  router.get("/:category/:id([0-9]+)/commands", rh.parseQ, checkCategory, director.checkDeviceId, rh.requireAuth("/director-readonly"), ph.getItemCommandsReq);
  router.get("/:category/:id([0-9]+)/bindings", rh.parseQ, checkCategory, director.checkDeviceId, rh.requireAuth("/director-readonly"), bindingManager.itemAvBindingReq);
  router.post("/:category/:id([0-9]+)/commands", rh.requireAuth("/director-readonly"), rh.parseQ, checkCategory, checkDeviceId, itemsRoutes.getCommandParameters, function (req_15, res_14) {
    itemsRoutes.sendItemCommand(req_15, res_14);
  });
  router.get("/:category/:id([0-9]+)/properties", rh.requireAuth("/director-readonly"), rh.parseQ, checkCategory, director.checkDeviceId, itemsRoutes.getPropertiesReqV1);
  router.post("/:category/:id([0-9]+)/properties", rh.requireAuth("/director-readonly"), rh.parseQ, checkCategory, director.checkDeviceId, itemsRoutes.postPropertiesReq);
  router.get("/:category/:id([0-9]+)/actions", rh.requireAuth("/director-readonly"), rh.parseQ, checkCategory, director.checkDeviceId, itemsRoutes.getActionsReq);
  router.post("/:category/:id([0-9]+)/actions", rh.requireAuth("/director-readonly"), rh.parseQ, checkCategory, director.checkDeviceId, itemsRoutes.postActionsReq);
  router.post("/:category/:id([0-9]+)/actions/:action", rh.requireAuth("/director-readonly"), rh.parseQ, checkCategory, director.checkDeviceId, itemsRoutes.postActionsReq);
  router.get("/:category/:id([0-9]+)/documentation", rh.requireAuth("/director-readonly"), rh.parseQ, checkCategory, director.checkDeviceId, itemsRoutes.getDocumentationReq);
  router.get("/:category/:id([0-9]+)/datatoui", rh.requireAuth("/director-readonly"), rh.parseQ, checkCategory, director.checkDeviceId, function (req_16, res_15) {
    var projItem_2 = req_16.locals.projItem;
    if (projItem_2.protocolId == projItem_2.id) director.subscribeSystemEvents(req_16, res_15, [String(projItem_2.id)], ["OnDataToUI"]); else director.subscribeSystemEvents(req_16, res_15, [String(projItem_2.id), String(projItem_2.protocolId)], ["OnDataToUI"]);
  });
  router.get("/:category/:id([0-9]+)/datatoui/html", rh.requireAuth("/director-readonly"), checkCategory, director.checkDeviceId, rh.genericSubscription);
  router.get("/:category/:proxy/:id([0-9]+)", rh.parseQ, checkCategory, director.checkDeviceId, rh.requireAuth("/director-readonly"), function (req_17, res_16, next_5) {
    itemsRoutes.getItemsReq(req_17, res_16, req_17.locals.q, req_17.locals.deviceId);
  });
  router.get("/:category/:proxy/:id([0-9]+)/variables", checkCategory, director.checkDeviceId, rh.parseQ, rh.requireAuth("/director-readonly"), function (req_18, res_17, next_6) {
    itemsRoutes.itemVariablesReq(req_18, res_17, undefined, req_18.locals.deviceId);
  });
  router.get("/:category/:proxy/:id([0-9]+)/network", rh.parseQ, checkCategory, director.checkDeviceId, rh.requireAuth("/director-readonly"), function (req_19, res_18, next_7) {
    itemsRoutes.getNetwork(req_19, res_18, req_19.locals.q, req_19.params.id);
  });
  router.get("/:category/:proxy/:id([0-9]+)/commands", rh.parseQ, checkCategory, director.checkDeviceId, rh.requireAuth("/director-readonly"), ph.getItemCommandsReq);
  router.post("/:category/:proxy/:id([0-9]+)/commands", rh.requireAuth("/director-readonly"), rh.parseQ, checkCategory, checkDeviceId, itemsRoutes.getCommandParameters, function (req_20, res_19) {
    itemsRoutes.sendItemCommand(req_20, res_19);
  });
  router.get("/:category/:proxy/:id([0-9]+)/properties", rh.requireAuth("/director-readonly"), rh.parseQ, checkCategory, director.checkDeviceId, itemsRoutes.getPropertiesReqV1);
  router.post("/:category/:proxy/:id([0-9]+)/properties", rh.requireAuth("/director-readonly"), rh.parseQ, checkCategory, director.checkDeviceId, itemsRoutes.postPropertiesReq);
  router.get("/:category/:proxy/:id([0-9]+)/actions", rh.requireAuth("/director-readonly"), rh.parseQ, checkCategory, director.checkDeviceId, function (req_21, res_20) {
    itemsRoutes.getActionsReq(req_21, res_20, req_21.locals.deviceId);
  });
  router.post("/:category/:proxy/:id([0-9]+)/actions", rh.requireAuth("/director-readonly"), rh.parseQ, checkCategory, director.checkDeviceId, function (req_22, res_21) {
    itemsRoutes.postActionsReq(req_22, res_21, req_22.locals.deviceId);
  });
  router.post("/:category/:proxy/:id([0-9]+)/actions/:action", rh.requireAuth("/director-readonly"), rh.parseQ, checkCategory, director.checkDeviceId, function (req_23, res_22) {
    itemsRoutes.postActionsReq(req_23, res_22, req_23.locals.deviceId);
  });
  router.get("/:category/:proxy/:id([0-9]+)/documentation", rh.requireAuth("/director-readonly"), rh.parseQ, checkCategory, director.checkDeviceId, function (req_24, res_23) {
    itemsRoutes.getDocumentationReq(req_24, res_23, req_24.locals.deviceId);
  });
  router.get("/:category/:proxy/:id([0-9]+)/datatoui", rh.requireAuth("/director-readonly"), rh.parseQ, checkCategory, director.checkDeviceId, function (req_25, res_24) {
    var projItem_3 = req_25.locals.projItem;
    if (projItem_3.protocolId == projItem_3.id) director.subscribeSystemEvents(req_25, res_24, [String(projItem_3.id)], ["OnDataToUI"]); else director.subscribeSystemEvents(req_25, res_24, [String(projItem_3.id), String(projItem_3.protocolId)], ["OnDataToUI"]);
  });
  router.get("/:category/:proxy/:id([0-9]+)/datatoui/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/:category/:proxy/variables", checkCategory, rh.parseQ, rh.requireAuth("/director-readonly"), function (req_26, res_25, next_8) {
    var q_8 = req_26.locals.q;
    var value_11 = rh.combineQand({
      id: {
        $in: req_26.locals.cache.proxyCache[req_26.params.category]
      }
    });
    value_11 = rh.combineQand(q_8, {
      proxy: req_26.params.proxy
    });
    var value_12 = sift(value_11, director.ItemTable);
    var items_3 = [];
    if (value_12.length == 0) {
      next_8();
      return;
    }
    _.each(value_12, function (arg1_9, arg2_8) {
      items_3.push(arg1_9.id);
    });
    q_8 = {
      id: {
        $in: items_3
      }
    };
    itemsRoutes.itemVariablesReq(req_26, res_25, q_8, undefined);
  });
  router.get("/:category/:proxy", rh.parseQ, checkCategory, rh.requireAuth("/director-readonly"), function (req_27, res_26, next_9) {
    var q_9 = req_27.locals.q;
    q_9 = rh.combineQand(q_9, {
      id: {
        $in: req_27.locals.cache.proxyCache[req_27.params.category]
      }
    });
    var value_13 = {
      proxy: req_27.params.proxy
    };
    var value_14 = sift(value_13, director.ItemTable);
    if (value_14.length == 0) {
      res_26.status(404).send({
        error: "Unknown proxy"
      });
      return;
    }
    q_9 = rh.combineQand(q_9, value_13);
    itemsRoutes.getItemsReq(req_27, res_26, q_9, undefined);
  });
  router.post("/:category/:proxy", rh.requireAuth("/director-readonly"), function (req_28, res_27) {
    res_27.status(400).send({
      error: "Unsupported route"
    });
  });
}
