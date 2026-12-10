// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var http = require("http");
var fs = require("fs");
var events = require("events");
var sift = require("sift");
var ph = require("./programmingHelper.js");
var queueAndThrottle = require("./queueAndThrottle.js");
var Promise = require("bluebird");
var dsdc;
var dsadc;
var director = null;
var bindingManager = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var updateService = null;
var itemsRoutes = null;
var proxyConvenience = null;
var dashboardConvenience;
var status = null;
exports = module.exports = new events.EventEmitter();
var specialDeviceEnumeration = {
  4294966295: {
    newId: -1001,
    name: "[Channels]"
  },
  4294966296: {
    newId: -1000,
    name: "[Movies]"
  },
  4294966297: {
    newId: -999,
    name: "[Browse CDs]"
  },
  4294966298: {
    newId: -998,
    name: "[Zones]"
  },
  4294966299: {
    newId: -997,
    name: "[Now Playing]"
  },
  4294966300: {
    newId: -996,
    name: "[Stations]"
  },
  4294966301: {
    newId: -995,
    name: "[Cameras]"
  },
  4294966302: {
    newId: -994,
    name: "[Motors & Sensors]"
  },
  4294966303: {
    newId: -993,
    name: "[Pools]"
  },
  4294966304: {
    newId: -992,
    name: "[Wakeup]"
  },
  4294966305: {
    newId: -991,
    name: "[Extras]"
  },
  4294966306: {
    newId: -990,
    name: "[Weather]"
  }
};
var getDeviceRoutes = {
  audio_devices: "GET_AUDIO_DEVICES",
  video_devices: "GET_VIDEO_DEVICES",
  listen_devices: "GET_LISTEN_DEVICES",
  watch_devices: "GET_WATCH_DEVICES",
  blind_devices: "GET_BLIND_DEVICES",
  camera_devices: "GET_CAMERA_DEVICES",
  thermostat_devices: "GET_THERMOSTAT_DEVICES",
  comfort_devices: "GET_COMFORT_DEVICES",
  security_devices: "GET_SECURITY_DEVICES",
  light_devices: "GET_LIGHT_DEVICES",
  light_scenes: "GET_LIGHT_SCENES",
  pool_devices: "GET_POOL_DEVICES",
  contactrelay_devices: "GET_CONTACTRELAY_DEVICES",
  movie_devices: "GET_MOVIE_DEVICES",
  music_devices: "GET_MUSIC_DEVICES",
  channel_devices: "GET_TV_DEVICES",
  station_devices: "GET_RADIO_DEVICES"
};
var putOrderRoutes = {
  listen_order: "SET_LISTEN_DEVICE_ORDER",
  watch_order: "SET_WATCH_DEVICE_ORDER",
  camera_order: "SET_CAMERA_DEVICE_ORDER",
  blind_order: "SET_BLIND_DEVICE_ORDER",
  thermostat_order: "SET_THERMOSTAT_DEVICE_ORDER",
  comfort_order: "SET_COMFORT_DEVICE_ORDER",
  light_order: "SET_LIGHT_DEVICE_ORDER",
  light_scene_order: "SET_LIGHT_SCENE_ORDER",
  pool_order: "SET_POOL_DEVICE_ORDER",
  security_order: "SET_SECURITY_DEVICE_ORDER",
  contactrelay_order: "SET_CONTACTRELAY_DEVICE_ORDER",
  station_order: "SET_RADIO_DEVICE_ORDER",
  music_order: "SET_MUSIC_DEVICE_ORDER",
  movie_order: "SET_MOVIE_DEVICE_ORDER",
  channel_order: "SET_TV_DEVICE_ORDER",
  listen_devices: "SET_LISTEN_DEVICE_ORDER",
  watch_devices: "SET_WATCH_DEVICE_ORDER",
  camera_devices: "SET_CAMERA_DEVICE_ORDER",
  blind_devices: "SET_BLIND_DEVICE_ORDER",
  thermostat_devices: "SET_THERMOSTAT_DEVICE_ORDER",
  comfort_devices: "SET_COMFORT_DEVICE_ORDER",
  light_devices: "SET_LIGHT_DEVICE_ORDER",
  light_scenes: "SET_LIGHT_SCENE_ORDER",
  pool_devices: "SET_POOL_DEVICE_ORDER",
  security_devices: "SET_SECURITY_DEVICE_ORDER",
  contactrelay_devices: "SET_CONTACTRELAY_DEVICE_ORDER",
  station_devices: "SET_RADIO_DEVICE_ORDER",
  music_devices: "SET_MUSIC_DEVICE_ORDER",
  movie_devices: "SET_MOVIE_DEVICE_ORDER",
  channel_devices: "SET_TV_DEVICE_ORDER"
};
var cache_key_map = {
  listen_order: "listen_devices",
  watch_order: "watch_devices",
  camera_order: "camera_devices",
  blind_order: "blind_devices",
  thermostat_order: "thermostat_devices",
  comfort_order: "comfort_devices",
  light_order: "light_devices",
  light_scene_order: "light_scenes",
  pool_order: "pool_devices",
  security_order: "security_devices",
  contactrelay_order: "contactrelay_devices",
  station_order: "station_devices",
  music_order: "music_devices",
  movie_order: "movie_devices",
  channel_order: "channel_devices",
  listen_devices: "listen_devices",
  watch_devices: "watch_devices",
  camera_devices: "camera_devices",
  blind_devices: "blind_devices",
  thermostat_devices: "thermostat_devices",
  comfort_devices: "comfort_devices",
  light_devices: "light_devices",
  light_scenes: "light_scenes",
  pool_devices: "pool_devices",
  security_devices: "security_devices",
  contactrelay_devices: "contactrelay_devices",
  station_devices: "station_devices",
  music_devices: "music_devices",
  movie_devices: "movie_devices",
  channel_devices: "channel_devices"
};
var initialized = false;
function processRoomDataToUI(arg1) {
  if (!arg1.iddevice) return;
  var value_2 = director.ItemTableIndexedByDevice[arg1.iddevice];
  if (value_2.type == 8 && arg1.data && (arg1.data.scenes_visible || arg1.data.scenes_hidden)) {
    setImmediate(function () {
      exports.emit("sceneVisibilityChanged", arg1);
    });
    var keys_2 = Object.keys(getDeviceRoutes);
    _.each(keys_2, function (arg1_2) {
      watchListenCache.timeoutCache(arg1.iddevice, arg1_2);
    });
  }
}
var roomDataToUIListeners = {};
function listenToRoomDataToUI() {
  var items = _.map(director.Items.projectItems.find({
    type: 8
  }), "id");
  var keys_3 = Object.keys(roomDataToUIListeners);
  var items_2 = _.map(items, function (arg1_3) {
    return String(arg1_3);
  });
  var value_3 = _.difference(keys_3, items_2);
  var value_4 = _.difference(items_2, keys_3);
  _.each(value_4, function (arg1_4) {
    roomDataToUIListeners[arg1_4] = processRoomDataToUI;
    director.onDataToUI(Number(arg1_4), processRoomDataToUI);
  });
  _.each(value_3, function (arg1_5) {
    delete roomDataToUIListeners[arg1_5];
    director.removeOnDataToUIListener(Number(arg1_5), processRoomDataToUI);
  });
  logger.info("Room DataToUI listeners: " + Object.keys(roomDataToUIListeners).length);
}
exports.init = function (arg1_6, arg2, arg3, arg4, arg5, arg6, arg7) {
  if (initialized) return router;
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  proxyConvenience = require("./proxyConvenience");
  status = require("./status");
  bindingManager = require("./bindingManager.js");
  if (!dsdc) dsdc = Promise.promisify(director.sendDeviceCommand);
  if (!dsadc) dsadc = Promise.promisify(director.sendAsyncDeviceCommand);
  dashboardConvenience = require("./dashboardConvenience.js");
  director.on("bProjectParsedByBroker", function (arg1_7) {
    listenToRoomDataToUI();
  });
  var callback = function () {
    var value_5 = director.Items.projectItems.find({
      type: 8
    });
    Promise.each(value_5, function (arg1_8) {
      watchListenCache.timeoutCache(arg1_8.id, "watch_devices");
      watchListenCache.timeoutCache(arg1_8.id, "listen_devices");
      watchListenCache.timeoutCache(arg1_8.id, "audio_devices");
      watchListenCache.timeoutCache(arg1_8.id, "video_devices");
      watchListenCache.timeoutCache(arg1_8.id, "movie_devices");
      watchListenCache.timeoutCache(arg1_8.id, "music_devices");
    });
  };
  director.on("OnMediaDeviceRemoved", function (arg1_9) {
    callback();
  });
  director.on("OnMediaDeviceAdded", function (arg1_10) {
    callback();
  });
  director.once("bProjectParsedByBroker", function (arg1_11) {
    var value_6 = director.Items.projectItems.find({
      control: "control4_agent_adv_lighting"
    })[0];
    if (value_6) {
      director.onDataToUI(value_6.id, function (arg1_12) {
        if (arg1_12.data.adv_scene_delete || arg1_12.data.adv_scene_added || arg1_12.data.adv_scene_modified) {
          var items_3 = _.map(director.Items.projectItems.find({
            type: 8
          }), "id");
          _.each(items_3, function (arg1_13) {
            watchListenCache.timeoutCache(arg1_13, "light_scenes");
          });
        }
      });
    }
    ssCache.flushCache();
  });
  director.on("OnItemRemoved", function (arg1_14) {
    if (arg1_14.idroom) {
      var keys_4 = Object.keys(getDeviceRoutes);
      _.each(keys_4, function (arg1_15) {
        watchListenCache.timeoutCache(arg1_14.idroom, arg1_15);
      });
      ssCache.flushCache();
    }
  });
  director.on("OnItemAdded", function (arg1_16) {
    if (arg1_16.idroom) {
      var keys_5 = Object.keys(getDeviceRoutes);
      _.each(keys_5, function (arg1_17) {
        watchListenCache.timeoutCache(arg1_16.idroom, arg1_17);
      });
      ssCache.flushCache();
    }
  });
  director.on("OnBindingAdded", function (arg1_18) {
    if (arg1_18.iddeviceconsumer) {
      var value_7 = director.ItemTableIndexedByDevice[arg1_18.iddeviceconsumer];
      if (value_7 && value_7.type == 8) {
        var keys_6 = Object.keys(getDeviceRoutes);
        _.each(keys_6, function (arg1_19) {
          watchListenCache.timeoutCache(value_7.id, arg1_19);
        });
        if (arg1_18.classname == "ONSCREEN_SELECTION") {
          ssCache.flushCache();
        }
      }
    }
  });
  director.on("OnBindingRemoved", function (arg1_20) {
    if (arg1_20.iddeviceconsumer) {
      var value_8 = director.ItemTableIndexedByDevice[arg1_20.iddeviceconsumer];
      if (value_8 && value_8.type == 8) {
        var keys_7 = Object.keys(getDeviceRoutes);
        _.each(keys_7, function (arg1_21) {
          watchListenCache.timeoutCache(value_8.id, arg1_21);
        });
        if (arg1_20.classname == "ONSCREEN_SELECTION") {
          ssCache.flushCache();
        }
      }
    }
  });
  director.on("OnProjectNew", function () {
    watchListenCache.clear();
  });
  director.on("OnPIP", function () {
    watchListenCache.clear();
  });
  director.on("bRoomItemDataChanged", function (arg1_22) {
    var keys_8 = Object.keys(getDeviceRoutes);
    _.each(keys_8, function (arg1_23) {
      watchListenCache.timeoutCache(arg1_22.id, arg1_23);
    });
    logger.info("Dirty room device data. Lets timeout the cache for its experience devices next time. Room ", arg1_22.name);
  });
  setupDashboard();
  initialized = true;
  return router;
};
var navCache = require("./navigatorCache.js");
var ssCache = navCache.navigatorCache({
  cacheFunction: function () {
    return new Promise(function (resolve_2, reject) {
      bindingManager.Connections_GetBindingsByClass("ONSCREEN_SELECTION", "Input", function (arg1_24, arg2_2) {
        if (arg1_24) {
          reject(arg1_24);
          return;
        }
        resolve_2(arg2_2);
      });
    });
  },
  cacheName: "screen_selection",
  objectLabel: "screen_selection"
});
var watchListenCache;
function setupDashboard() {
  watchListenCache = queueAndThrottle.cacheWithArgs({
    cachedFunction: helper,
    cacheTimeout: -1,
    cacheName: "updateWatchListenCache"
  });
  function helper(roomIdArg, arg2_3) {
    var items_4 = [];
    return helper_5(roomIdArg, getDeviceRoutes[arg2_3]).then(function (arg1_25) {
      var value_9 = 0;
      if (arg1_25 && arg1_25.visible && arg1_25.visible.length > 0) for (let value_10 = 0; value_10 < arg1_25.visible.length; value_10++) {
        let value_12 = arg1_25.visible[value_10];
        if (Object.keys(value_12).length > 0) {
          if (!value_12.category) value_12.category = [arg2_3];
          value_12.roomId = roomIdArg;
          value_12.visible = true;
          value_12.order = value_9++;
          items_4.push(value_12);
        }
      }
      value_9 = 0;
      if (arg1_25 && arg1_25.hidden && arg1_25.hidden.length > 0) for (let value_11 = 0; value_11 < arg1_25.hidden.length; value_11++) {
        let value_13 = arg1_25.hidden[value_11];
        if (Object.keys(value_13).length > 0) {
          if (!value_13.category) value_13.category = [arg2_3];
          value_13.visible = false;
          value_13.roomId = roomIdArg;
          value_13.order = value_9++;
          items_4.push(value_13);
        }
      }
    }).then(function () {
      if (items_4.length > 0) return items_4;
    }).catch(function (error_2) {
      logger.error("Error assembling cache: ", error_2.message);
    });
  }
  dashboardConvenience.registerDashboardTile({
    name: "Experience Devices",
    desc: "Experience Devices across the whole project and their visibility",
    params: {
      rooms: "Optional list of room ids",
      category: "Optional categories, comma separated",
      fields: "Pick and choose the fields"
    },
    handler: function (arg1_26) {
      var value_14 = (arg1_26.fields || "*").split(",");
      var value_15 = (arg1_26.category || "").split(",");
      var items_5 = [];
      if (typeof arg1_26.rooms != "undefined") items_5 = String(arg1_26.rooms).split(","); else items_5 = _.map(director.Items.projectItems.find({
        type: 8
      }), "id");
      if (value_15.length == 0 || value_15[0] == "") value_15 = Object.keys(getDeviceRoutes);
      var items_6 = [];
      _.each(value_15, function (arg1_27) {
        _.each(items_5, function (arg1_28) {
          items_6.push(watchListenCache.enqueue(Number(arg1_28), arg1_27));
        });
      });
      return Promise.all(items_6).then(function (arg1_29) {
        arg1_29 = _.compact(arg1_29);
        if (value_14[0] != "*") {
          arg1_29 = rh.filterItems(arg1_29, value_14, false);
        }
        return arg1_29;
      });
    }
  });
  function helper_2(arg1_30, arg2_4, arg3_2) {
    var value_16;
    if (Array.isArray(arg2_4) && arg2_4.length == 1 && arg2_4[0] == "") value_16 = Object.keys(getDeviceRoutes); else value_16 = arg2_4;
    return Promise.map(value_16, function (arg1_31) {
      return watchListenCache.enqueue(arg1_30, arg1_31).then(function (arg1_32) {
        if (arg3_2 && Array.isArray(arg3_2) && arg3_2.length > 0) arg1_32 = rh.filterItems(arg1_32, arg3_2, false);
        var value_17 = {};
        value_17[arg1_31] = arg1_32;
        return value_17;
      });
    });
  }
  function helper_3(arg1_33) {
    return proxyConvenience.cacheDevices.enqueue().then(function (arg1_34) {
      if (!Array.isArray(arg1_33)) arg1_33 = [arg1_33];
      for (var value_18 = 0; value_18 < arg1_33.length; value_18++) {
        var value_19 = arg1_33[value_18];
        if (!value_19.id) continue;
        var value_20 = director.ItemTableIndexedByDevice[value_19.id];
        if (value_20) {
          value_19.siteId = value_20.siteId;
          value_19.siteName = value_20.siteName;
          value_19.buildingId = value_20.buildingId;
          value_19.buildingName = value_20.buildingName;
          value_19.floorId = value_20.floorId;
          value_19.floorName = value_20.floorName;
          value_19.roomId = value_20.roomId;
          value_19.roomName = value_20.roomName;
          value_19.name = value_20.name;
          value_19.category = arg1_34.revProxyCache[value_19.id];
        }
      }
      return arg1_33;
    });
  }
  function helper_4(arg1_35) {
    var value_21 = rh.parseXML(arg1_35);
    var items_7 = [];
    if (value_21 && value_21.c4soap) {
      _.each(value_21.c4soap, function (items_7Arg) {
        if (typeof items_7Arg == "object") {
          var keys_9 = Object.keys(items_7Arg);
          if (Array.isArray(keys_9)) {
            if (keys_9[0] == "$t" && keys_9[1]) keys_9 = keys_9[1]; else keys_9 = keys_9[0];
          }
          if (keys_9 && keys_9.length > 0) items_7 = items_7Arg[keys_9]; else items_7 = items_7Arg;
        }
      });
    }
    if (!Array.isArray(items_7)) items_7 = [items_7];
    _.each(items_7, function (arg1_36) {
      var value_22 = specialDeviceEnumeration[arg1_36.id];
      if (value_22) {
        arg1_36.name = value_22.name;
        arg1_36.id = value_22.newId;
      }
    });
    return items_7;
  }
  function helper_5(arg1_37, arg2_5) {
    var value_23;
    var value_24;
    return dsdc(arg1_37, arg2_5, {
      storage: 1
    }).then(function (arg1_38) {
      value_23 = helper_4(arg1_38);
      return dsdc(arg1_37, arg2_5, {
        storage: 1,
        hidden: 1
      });
    }).then(function (arg1_39) {
      value_24 = helper_4(arg1_39);
      if (["GET_AUDIO_DEVICES", "GET_VIDEO_DEVICES"].indexOf(arg2_5) != -1) {
        return Promise.resolve(helper_3(value_23));
      } else if (arg2_5 != "GET_LIGHT_SCENES") {
        return Promise.all([helper_3(value_23), helper_3(value_24)]).spread(function (arg1_40, arg2_6) {
          return Promise.resolve({
            visible: arg1_40,
            hidden: arg2_6
          });
        });
      } else return Promise.resolve({
        visible: value_23,
        hidden: value_24
      });
    });
  }
  router.get("/", rh.requireAuth("/director-readonly,/rooms"), rh.parseQ, function (req, res) {
    req.locals.q = rh.combineQand(req.locals.q, {
      proxy: "roomdevice"
    });
    if (req.locals.fl.length == 0) req.locals.fl = ["name", "id", "siteName", "siteId", "floorName", "floorId", "buildingName", "buildingId", "roomHidden", "tempHidden", "type", "typeName", "parentId", "largeImage", "smallImage"];
    itemsRoutes.getItemsReq(req, res, req.locals.q, undefined);
  });
  router.get("/:id([0-9]+)", rh.parseQ, helper_10, rh.requireAuth("/director-readonly,/rooms"), function (req_2, res_2) {
    var deviceId_2 = req_2.locals.deviceId;
    itemsRoutes.getItemsReq(req_2, res_2, undefined, deviceId_2);
    if (req_2.locals.fl.length == 0) req_2.locals.fl = ["name", "id", "siteName", "siteId", "floorName", "floorId", "buildingName", "buildingId", "roomHidden", "tempHidden", "type", "typeName", "parentId", "largeImage", "smallImage"];
  });
  function helper_6(arg1_41, res_3) {
    var deviceId_3 = arg1_41.locals.deviceId;
    var value_25 = director.ItemTableIndexedByDevice[deviceId_3];
    if (!value_25) {
      res_3.status(400).send({
        error: "Unknown room id " + deviceId_3
      });
      return;
    }
    var optionalParam = rh.getOptionalParam(arg1_41.body, "roomHidden", "boolean");
    var optionalParam_2 = rh.getOptionalParam(arg1_41.body, "tempHidden", "boolean");
    Promise.try(function () {
      if (typeof optionalParam_2 !== "undefined") return dsdc(deviceId_3, "SET_TEMP_HIDDEN", {
        HIDDEN: optionalParam_2 ? 1 : 0
      }); else return Promise.resolve();
    }).then(function () {
      if (typeof optionalParam !== "undefined") return dsdc(deviceId_3, "SET_HIDE_ROOM", {
        HIDDEN: optionalParam ? 1 : 0
      }); else return Promise.resolve();
    }).then(function () {
      res_3.send({});
    }).catch(function (error_3) {
      res_3.status(400).send({
        error: error_3.message
      });
    });
  }
  router.put("/:id([0-9]+)", helper_10, rh.requireAuth("/director-readonly,/rooms"), helper_6);
  router.post("/:id([0-9]+)", helper_10, rh.requireAuth("/director-readonly,/rooms"), helper_6);
  function helper_7(req_3, res_4, arg3_3) {
    var deviceId_4 = req_3.locals.deviceId;
    var device_type_2 = req_3.params.device_type;
    var optionalQueryParam = rh.getOptionalQueryParam(req_3.query.FLATTEN, false);
    if (!getDeviceRoutes[device_type_2]) {
      arg3_3();
      return;
    }
    var value_26 = director.ItemTableIndexedByDevice[deviceId_4];
    if (value_26.typeName !== "room") {
      res_4.status(400).send({
        error: "Device " + deviceId_4 + " not a room."
      });
      return;
    }
    watchListenCache.enqueue(deviceId_4, device_type_2).then(function (arg1_42) {
      var value_27 = req_3.locals.fl || [];
      if (!optionalQueryParam) {
        var items_8 = _.filter(arg1_42, {
          visible: true
        });
        if (value_27 && Array.isArray(value_27) && value_27.length > 0) items_8 = rh.filterItems(items_8, value_27, false);
        var items_9 = _.filter(arg1_42, {
          visible: false
        });
        if (value_27 && Array.isArray(value_27) && value_27.length > 0) items_9 = rh.filterItems(items_9, value_27, false);
        res_4.send({
          visible: items_8,
          hidden: items_9
        });
      } else {
        if (value_27 && Array.isArray(value_27) && value_27.length > 0) arg1_42 = rh.filterItems(arg1_42, value_27, false);
        res_4.send(arg1_42);
      }
    });
  }
  exports.getDevices = helper_5;
  exports.getDeviceRoutes = getDeviceRoutes;
  router.get("/:id([0-9]+)/variables", rh.parseQ, helper_10, function (req_4, res_5) {
    itemsRoutes.itemVariablesReq(req_4, res_5, undefined, req_4.locals.deviceId);
  });
  router.get("/:id([0-9]+)/commands", rh.parseQ, helper_10, ph.getItemCommandsReq);
  router.get("/:id([0-9]+)/:device_type", rh.parseQ, helper_10, rh.requireAuth("/director-readonly,/rooms"), helper_7);
  router.get("/:id([0-9]+)/properties/:device_type", rh.parseQ, helper_10, rh.requireAuth("/director-readonly,/rooms"), helper_7);
  router.get("/:device_type", rh.requireAuth("/director-readonly,/rooms"), rh.parseQ, function (req_5, res_6, next_2) {
    var device_type_3 = req_5.params.device_type;
    if (!getDeviceRoutes[device_type_3]) {
      return res_6.status(400).send({
        error: device_type_3 + " is not a device type."
      });
    }
    var value_28 = director.Items.projectItems.find({
      type: 8
    });
    var items_10 = [];
    Promise.each(value_28, function (arg1_43) {
      var id_2 = arg1_43.id;
      return watchListenCache.enqueue(id_2, device_type_3).then(function (arg1_44) {
        var value_29 = req_5.locals.fl || [];
        if (value_29 && Array.isArray(value_29) && value_29.length > 0) arg1_44 = rh.filterItems(arg1_44, value_29, false);
        var value_30 = {
          id: arg1_43.id,
          name: arg1_43.name
        };
        value_30[device_type_3] = arg1_44;
        items_10.push(value_30);
      });
    }).then(function () {
      res_6.send(items_10);
    });
  });
  router.get("/:id([0-9]+)/media", rh.parseQ, helper_10, rh.requireAuth("/director-readonly,/rooms"), function (req_6, res_7) {
    var deviceId_5 = req_6.locals.deviceId;
    var value_31 = director.ItemTableIndexedByDevice[deviceId_5];
    if (value_31.typeName !== "room") {
      res_7.status(400).send({
        error: "Device " + deviceId_5 + " not a room."
      });
      return;
    }
    var value_32 = {};
    helper_5(deviceId_5, getDeviceRoutes.watch_devices).then(function (watch_devicesArg) {
      var value_33 = req_6.locals.fl || [];
      if (value_33 && Array.isArray(value_33) && value_33.length > 0) watch_devicesArg = rh.filterItems(watch_devicesArg, value_33, false);
      value_32.watch_devices = watch_devicesArg;
    }).then(function () {
      return helper_5(deviceId_5, getDeviceRoutes.listen_devices);
    }).then(function (listen_devicesArg) {
      var value_34 = req_6.locals.fl || [];
      if (value_34 && Array.isArray(value_34) && value_34.length > 0) listen_devicesArg = rh.filterItems(listen_devicesArg, value_34, false);
      value_32.listen_devices = listen_devicesArg;
    }).then(function () {
      res_7.send(value_32);
    });
  });
  router.get("/:id([0-9]+)/media/:device_type", rh.parseQ, helper_10, rh.requireAuth("/director-readonly,/rooms"), helper_7);
  function helper_8(req_7) {
    return new Promise(function (resolve_3, reject_2) {
      var deviceId_6 = req_7.locals.deviceId;
      var devicedata_2 = req_7.body.devicedata;
      var ordertype_2 = req_7.params.ordertype;
      if (!putOrderRoutes.hasOwnProperty(ordertype_2)) {
        reject_2(new helper_11());
        return;
      }
      if (req_7.body.hasOwnProperty("visible") || req_7.body.hasOwnProperty("hidden")) {
        var value_35 = req_7.body.hidden || [];
        var value_36 = req_7.body.visible || [];
        devicedata_2 = {
          device: []
        };
        for (var value_37 = 0; value_37 < value_36.length; value_37++) {
          var value_38 = value_36[value_37];
          devicedata_2.device.push({
            deviceid: value_38,
            order: value_37 + 1,
            hidden: 0
          });
        }
        for (value_37 = 0; value_37 < value_35.length; value_37++) {
          value_38 = value_35[value_37];
          devicedata_2.device.push({
            deviceid: value_38,
            order: value_37 + 1,
            hidden: 1
          });
        }
      }
      if (!devicedata_2 || !devicedata_2.device) {
        reject_2({
          error: "Must supply devicedata json"
        });
        return;
      }
      devicedata_2 = devicedata_2.device;
      var value_39 = director.ItemTableIndexedByDevice[deviceId_6];
      if (value_39.typeName !== "room") {
        reject_2({
          error: "Device " + deviceId_6 + " not a room."
        });
        return;
      }
      resolve_3({
        roomId: deviceId_6,
        device_data: devicedata_2,
        order_type: ordertype_2
      });
    });
  }
  function helper_9(arg1_45, arg2_7, arg3_4) {
    var value_40 = "<device> <deviceid>{0}</deviceid> <order>{1}</order> <hidden>{2}</hidden></device>";
    var value_41 = "<devicedata>";
    _.each(arg3_4, function (arg1_46) {
      var value_42 = value_40.format(arg1_46.deviceid, arg1_46.order, arg1_46.hidden);
      value_41 = value_41 + value_42;
    });
    value_41 = value_41 + "</devicedata>";
    return dsdc(arg2_7, arg1_45, {
      DEVICE_DATA_XML: {
        type: "XML",
        value: value_41
      }
    });
  }
  function helper_10(req_8, arg2_8, arg3_5) {
    if (!req_8.locals) req_8.locals = {};
    var id_3 = req_8.params.id;
    req_8.locals.deviceId = Number(id_3);
    if (!Number.isNaN(Number(id_3))) {
      id_3 = Number(id_3);
      var value_43 = null;
      value_43 = director.ItemTableIndexedByDevice[id_3];
      if (!value_43) {
        arg2_8.status(404).send({
          error: "item not found"
        });
        return;
      }
      if (value_43.type != 8) {
        arg2_8.status(400).send({
          error: "item not a room"
        });
        return;
      }
      req_8.locals.projItem = value_43;
    } else {
      arg3_5(new Error("not a valid id"));
    }
    arg3_5();
  }
  function helper_11(messageArg) {
    this.message = messageArg;
    this.name = "DeviceTypeNotFoundError";
  }
  util.inherits(helper_11, Error);
  function helper_12(arg1_47, res_8, arg3_6) {
    var value_44;
    helper_8(arg1_47).then(function (value_44Arg) {
      value_44 = value_44Arg;
      return helper_9(putOrderRoutes[value_44.order_type], value_44.roomId, value_44.device_data);
    }).then(function () {
      return watchListenCache.timeoutCache(value_44.roomId, cache_key_map[value_44.order_type]);
    }).then(function () {
      res_8.send({});
    }).catch(helper_11, function (error_4) {
      arg3_6();
    }).catch(function (error_5) {
      res_8.status(400).send(error_5);
    });
  }
  function helper_13(arg1_48, arg2_9, arg3_7) {
    itemsRoutes.getCommandParameters(arg1_48, arg2_9, arg3_7);
  }
  router.post("/:id([0-9]+)/commands", helper_13, rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_9, res_9) {
    itemsRoutes.sendItemCommand(req_9, res_9);
  });
  router.post("/:id([0-9]+)/commands/:command", rh.requireAuth("/director-readonly,/rooms"), helper_10, helper_13, function (req_10, res_10) {
    itemsRoutes.sendItemCommand(req_10, res_10);
  });
  router.get("/:id([0-9]+)/properties", rh.requireAuth("/director-readonly,/rooms"), helper_10, itemsRoutes.getPropertiesReqV1);
  router.post("/:id([0-9]+)/properties", rh.requireAuth("/director-readonly,/rooms"), helper_10, itemsRoutes.postPropertiesReq);
  router.get("/:id([0-9]+)/actions", rh.requireAuth("/director-readonly,/rooms"), helper_10, itemsRoutes.getActionsReq);
  router.get("/:id([0-9]+)/documentation", rh.requireAuth("/director-readonly,/rooms"), helper_10, itemsRoutes.getDocumentationReq);
  router.post("/:id([0-9]+)/actions", rh.requireAuth("/director-readonly,/rooms"), helper_10, itemsRoutes.postActionsReq);
  router.post("/:id([0-9]+)/actions/:action", rh.requireAuth("/director-readonly,/rooms"), helper_10, itemsRoutes.postActionsReq);
  router.put("/:id([0-9]+)/:ordertype", helper_10, rh.requireAuth("/director-readonly,/rooms"), helper_10, helper_12);
  router.post("/:id([0-9]+)/:ordertype", helper_10, rh.requireAuth("/director-readonly,/rooms"), helper_10, helper_12);
  router.post("/:id([0-9]+)/properties/:ordertype", helper_10, rh.requireAuth("/director-readonly,/rooms"), helper_10, helper_12);
  function helper_14(arg1_49, arg2_10) {
    var value_45 = false;
    _.each(arg2_10.visible, function (arg1_50) {
      if (arg1_50.id == arg1_49) value_45 = true;
    });
    _.each(arg2_10.hidden, function (arg1_51) {
      if (arg1_51.id == arg1_49) value_45 = true;
    });
    return value_45;
  }
  function helper_15(req_11, res_11) {
    var deviceId_7 = req_11.locals.deviceId;
    var did_2 = req_11.params.did;
    helper_5(deviceId_7, getDeviceRoutes.watch_devices).then(function (arg1_52) {
      if (helper_14(did_2, arg1_52)) {
        dsdc(deviceId_7, "SELECT_VIDEO_DEVICE", {
          deviceid: did_2
        }).then(function (arg1_53) {
          res_11.send({});
        }).catch(function (error_6) {
          res_11.status(400).send({
            error: error_6.message
          });
        });
      } else res_11.status(400).send({
        error: "unknown watch device"
      });
    });
  }
  router.put("/:id([0-9]+)/watch_devices/:did", rh.requireAuth("/director-readonly,/rooms"), helper_10, helper_15);
  router.post("/:id([0-9]+)/media/watch_devices/:did", rh.requireAuth("/director-readonly,/rooms"), helper_10, helper_15);
  function helper_16(req_12, res_12) {
    var deviceId_8 = req_12.locals.deviceId;
    var did_3 = req_12.params.did;
    helper_5(deviceId_8, getDeviceRoutes.listen_devices).then(function (arg1_54) {
      if (helper_14(did_3, arg1_54)) {
        dsdc(deviceId_8, "SELECT_AUDIO_DEVICE", {
          deviceid: did_3
        }).then(function (arg1_55) {
          res_12.send({});
        }).catch(function (error_7) {
          res_12.status(400).send({
            error: error_7.message
          });
        });
      } else res_12.status(400).send({
        error: "unknown listen device"
      });
    });
  }
  router.put("/:id([0-9]+)/listen_devices/:did", rh.requireAuth("/director-readonly,/rooms"), helper_10, helper_16);
  router.post("/:id([0-9]+)/media/listen_devices/:did", rh.requireAuth("/director-readonly,/rooms"), helper_10, helper_16);
  router.get("/:id([0-9]+)/media/broadcast_video", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_13, res_13) {
    dsdc(req_13.locals.deviceId, "GET_VIDEO_MEDIA", {
      type: "BROADCAST_VIDEO"
    }).then(function (arg1_56) {
      var value_46 = rh.trimResponseXMLArray(arg1_56, "media.broadcasts", "broadcast");
      res_13.send(value_46);
    }).catch(function (error_8) {
      res_13.status(400).send({
        error: error_8.message
      });
    });
  });
  router.get("/:id([0-9]+)/media/broadcast_audio", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_14, res_14) {
    dsdc(req_14.locals.deviceId, "GET_AUDIO_MEDIA", {
      type: "BROADCAST_AUDIO"
    }).then(function (arg1_57) {
      var value_47 = rh.trimResponseXMLArray(arg1_57, "media.broadcasts", "broadcast");
      res_14.send(value_47);
    }).catch(function (error_9) {
      res_14.status(400).send({
        error: error_9.message
      });
    });
  });
  function helper_17(arg1_58) {
    if (!arg1_58) arg1_58 = "ALBUM"; else if (typeof arg1_58 == "string") {
      if (arg1_58.toLowerCase() == "digital") arg1_58 = "ALBUM_MP3"; else if (arg1_58.toLowerCase() == "cd") arg1_58 = "ALBUM_CD"; else arg1_58 = "ALBUM";
    }
    return arg1_58;
  }
  router.get("/:id([0-9]+)/media/albums", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_15, res_15) {
    var value_48 = helper_17(req_15.query.TYPE);
    var optionalQueryParam_2 = rh.getOptionalQueryParam(req_15.query.LIMIT, undefined);
    var optionalQueryParam_3 = rh.getOptionalQueryParam(req_15.query.OFFSET, undefined);
    var value_49 = {
      type: value_48
    };
    if (typeof optionalQueryParam_2 != "undefined") value_49.limit = optionalQueryParam_2;
    if (typeof optionalQueryParam_3 != "undefined") value_49.offset = optionalQueryParam_3;
    dsdc(req_15.locals.deviceId, "GET_AUDIO_MEDIA", value_49).then(function (arg1_59) {
      var value_50 = rh.trimResponseXMLArray(arg1_59, "media.albums", "album");
      res_15.send(value_50);
    }).catch(function (error_10) {
      res_15.status(400).send({
        error: error_10.message
      });
    });
  });
  router.get("/:id([0-9]+)/media/movies", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_16, res_16) {
    var number = Number(rh.getOptionalQueryParam(req_16.query.LIMIT, undefined));
    var number_2 = Number(rh.getOptionalQueryParam(req_16.query.OFFSET, undefined));
    var value_51 = {
      type: "MOVIE"
    };
    if (!isNaN(number)) value_51.limit = number;
    if (!isNaN(number_2)) value_51.offset = number_2;
    dsdc(req_16.locals.deviceId, "GET_VIDEO_MEDIA", value_51).then(function (arg1_60) {
      var value_52 = rh.trimResponseXMLArray(arg1_60, "media.movies", "movie");
      if (!isNaN(number) && !isNaN(number_2)) res_16.send(value_52.slice(number_2, number_2 + number)); else res_16.send(value_52);
    }).catch(function (error_11) {
      res_16.status(400).send({
        error: error_11.message
      });
    });
  });
  router.get("/:id([0-9]+)/media/albums/playlists", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_17, res_17) {
    var value_53 = {
      type: "PLAYLIST"
    };
    dsdc(req_17.locals.deviceId, "GET_AUDIO_MEDIA", value_53).then(function (arg1_61) {
      var value_54 = rh.trimResponseXMLArray(arg1_61, "media.playlists", "playlist");
      res_17.send(value_54);
    }).catch(function (error_12) {
      res_17.status(400).send({
        error: error_12.message
      });
    });
  });
  router.post("/:id([0-9]+)/media/broadcast_audio/:broadcast_audio_mediaId", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_18, res_18) {
    dsdc(req_18.locals.deviceId, "SELECT_AUDIO_MEDIA", {
      mediaid: req_18.params.broadcast_audio_mediaId,
      type: "BROADCAST_AUDIO"
    }).then(function (arg1_62) {
      res_18.send({});
    }).catch(function (error_13) {
      res_18.status(400).send({
        error: error_13.message
      });
    });
  });
  router.post("/:id([0-9]+)/media/broadcast_video/:broadcast_video_mediaId([0-9]+)", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_19, res_19) {
    dsdc(req_19.locals.deviceId, "SELECT_VIDEO_MEDIA", {
      mediaid: req_19.params.broadcast_video_mediaId,
      type: "BROADCAST_VIDEO"
    }).then(function (arg1_63) {
      res_19.send({});
    }).catch(function (error_14) {
      res_19.status(400).send({
        error: error_14.message
      });
    });
  });
  router.get("/:id([0-9]+)/media/albums/artists", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_20, res_20) {
    var value_55 = helper_17(req_20.query.TYPE);
    if (value_55 == "ALBUM") {
      res_20.status(400).send({
        error: "Must supply type=digital or cd to search artists"
      });
      return;
    }
    var optionalQueryParam_4 = rh.getOptionalQueryParam(req_20.query.LIMIT, undefined);
    var optionalQueryParam_5 = rh.getOptionalQueryParam(req_20.query.OFFSET, undefined);
    var value_56 = {
      type: value_55,
      category: "artist"
    };
    if (typeof optionalQueryParam_4 != "undefined") value_56.limit = optionalQueryParam_4;
    if (typeof optionalQueryParam_5 != "undefined") value_56.offset = optionalQueryParam_5;
    dsdc(req_20.locals.deviceId, "GET_AUDIO_MEDIA", value_56).then(function (arg1_64) {
      var value_57 = rh.trimResponseXMLArray(arg1_64, "media.artists", "artist");
      res_20.send(value_57);
    }).catch(function (error_15) {
      res_20.status(400).send({
        error: error_15.message
      });
    });
  });
  router.get("/:id([0-9]+)/media/albums/artists/:artist", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_21, res_21) {
    try {
      const artist_2 = req_21.params.artist;
      const value_58 = helper_17(req_21.query.TYPE);
      const optionalQueryParam_6 = rh.getOptionalQueryParam(req_21.query.LIMIT, undefined);
      const optionalQueryParam_7 = rh.getOptionalQueryParam(req_21.query.OFFSET, undefined);
      if (value_58 === "ALBUM") {
        return res_21.status(400).send({
          error: "Must supply type=digital or cd to search artists"
        });
      }
      const value_59 = {
        type: value_58,
        category: "artist",
        filter: artist_2
      };
      if (typeof optionalQueryParam_6 !== "undefined") {
        value_59.limit = optionalQueryParam_6;
      }
      if (typeof optionalQueryParam_7 !== "undefined") {
        value_59.offset = optionalQueryParam_7;
      }
      dsdc(req_21.locals.deviceId, "GET_AUDIO_MEDIA", value_59).then(function (arg1_65) {
        const value_60 = rh.trimResponseXMLArray(arg1_65, "media.albums", "album");
        return res_21.send(value_60);
      });
    } catch (error_16) {
      if (error_16.message) {
        return res_21.status(400).send({
          error: error_16.message
        });
      } else {
        return res_21.status(400).send({
          error: error_16
        });
      }
    }
  });
  router.get("/:id([0-9]+)/media/albums/artists/:artist/songs", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_22, res_22) {
    const artist_3 = req_22.params.artist;
    var value_61 = helper_17(req_22.query.TYPE);
    var value_62 = rh.stringToBoolean(req_22.query.INCLUDEIMAGE);
    if (value_61 == "ALBUM") {
      res_22.status(400).send({
        error: "Must supply type=digital or cd to search artists"
      });
      return;
    }
    var optionalQueryParam_8 = rh.getOptionalQueryParam(req_22.query.LIMIT, undefined);
    var optionalQueryParam_9 = rh.getOptionalQueryParam(req_22.query.OFFSET, undefined);
    var value_63 = {
      type: value_61,
      category: "artist",
      filter: artist_3
    };
    if (typeof optionalQueryParam_8 != "undefined") value_63.limit = optionalQueryParam_8;
    if (typeof optionalQueryParam_9 != "undefined") value_63.offset = optionalQueryParam_9;
    dsdc(req_22.locals.deviceId, "GET_AUDIO_MEDIA", value_63).then(function (arg1_66) {
      var value_64 = rh.trimResponseXMLArray(arg1_66, "media.albums", "album");
      return Promise.map(value_64, function (arg1_67) {
        var value_65 = {
          mediaid: arg1_67.id,
          type: "ALBUM",
          getimg: value_62 ? 1 : 0
        };
        return dsdc(req_22.locals.deviceId, "GET_MEDIA_INFO", value_65);
      }).then(function (arg1_68) {
        var items_11 = [];
        _.each(arg1_68, function (arg1_69) {
          var media_2 = rh.parser.toJson(arg1_69, {
            sanitize: false,
            object: true
          }).c4soap.media;
          if (!media_2.album) media_2 = {}; else media_2 = media_2.album;
          if (media_2.songs && media_2.songs.song) media_2.songs = media_2.songs.song;
          if (!Array.isArray(media_2.songs)) media_2.songs = [media_2.songs];
          _.each(media_2.songs, function (arg1_70) {
            items_11.push(arg1_70);
          });
        });
        res_22.send(items_11);
      });
    }).catch(function (error_17) {
      res_22.status(400).send({
        error: error_17.message
      });
    });
  });
  router.get("/:id([0-9]+)/media/albums/genres", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_23, res_23) {
    var value_66 = helper_17(req_23.query.TYPE);
    if (value_66 == "ALBUM") {
      res_23.status(400).send({
        error: "Must supply type=digital or cd to search artists"
      });
      return;
    }
    var value_67 = {
      type: value_66,
      category: "genre"
    };
    var optionalQueryParam_10 = rh.getOptionalQueryParam(req_23.query.LIMIT, undefined);
    var optionalQueryParam_11 = rh.getOptionalQueryParam(req_23.query.OFFSET, undefined);
    if (typeof optionalQueryParam_10 != "undefined") value_67.limit = optionalQueryParam_10;
    if (typeof optionalQueryParam_11 != "undefined") value_67.offset = optionalQueryParam_11;
    dsdc(req_23.locals.deviceId, "GET_AUDIO_MEDIA", value_67).then(function (arg1_71) {
      var value_68 = rh.trimResponseXMLArray(arg1_71, "media.genres", "genre");
      res_23.send(value_68);
    }).catch(function (error_18) {
      res_23.status(400).send({
        error: error_18.message
      });
    });
  });
  router.get("/:id([0-9]+)/media/albums/genres/:genre", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_24, res_24) {
    var value_69 = helper_17(req_24.query.TYPE);
    if (value_69 == "ALBUM") {
      res_24.status(400).send({
        error: "Must supply type=digital or cd to search artists"
      });
      return;
    }
    var value_70 = {
      type: value_69,
      category: "genre",
      filter: req_24.params.genre
    };
    var optionalQueryParam_12 = rh.getOptionalQueryParam(req_24.query.LIMIT, undefined);
    var optionalQueryParam_13 = rh.getOptionalQueryParam(req_24.query.OFFSET, undefined);
    if (typeof optionalQueryParam_12 != "undefined") value_70.limit = optionalQueryParam_12;
    if (typeof optionalQueryParam_13 != "undefined") value_70.offset = optionalQueryParam_13;
    dsdc(req_24.locals.deviceId, "GET_AUDIO_MEDIA", value_70).then(function (arg1_72) {
      var value_71 = rh.trimResponseXMLArray(arg1_72, "media.albums", "album");
      res_24.send(value_71);
    }).catch(function (error_19) {
      res_24.status(400).send({
        error: error_19.message
      });
    });
  });
  router.get("/:id([0-9]+)/media/albums/genres/:genre/artists", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_25, res_25) {
    var value_72 = helper_17(req_25.query.TYPE);
    if (value_72 == "ALBUM") {
      res_25.status(400).send({
        error: "Must supply type=digital or cd to search artists"
      });
      return;
    }
    var value_73 = {
      type: value_72,
      category: "genreByArtist",
      filter: req_25.params.genre
    };
    dsdc(req_25.locals.deviceId, "GET_AUDIO_MEDIA", value_73).then(function (arg1_73) {
      var value_74 = rh.trimResponseXMLArray(arg1_73, "media.artists", "artist");
      res_25.send(value_74);
    }).catch(function (error_20) {
      res_25.status(400).send({
        error: error_20.message
      });
    });
  });
  router.get("/:id([0-9]+)/media/albums/genres/:genre/artists/:artist", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_26, res_26) {
    var value_75 = helper_17(req_26.query.TYPE);
    if (value_75 == "ALBUM") {
      res_26.status(400).send({
        error: "Must supply type=digital or cd to search artists"
      });
      return;
    }
    var value_76 = {
      type: value_75,
      category: "genreByArtist2",
      filter: req_26.params.genre + "|" + req_26.params.artist
    };
    dsdc(req_26.locals.deviceId, "GET_AUDIO_MEDIA", value_76).then(function (arg1_74) {
      var value_77 = rh.trimResponseXMLArray(arg1_74, "media.albums", "album");
      res_26.send(value_77);
    }).catch(function (error_21) {
      res_26.status(400).send({
        error: error_21.message
      });
    });
  });
  router.get("/:id([0-9]+)/media/albums/alpha", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_27, res_27) {
    var value_78 = {
      type: "ALBUM_ALPHA"
    };
    dsdc(req_27.locals.deviceId, "GET_AUDIO_MEDIA", value_78).then(function (arg1_75) {
      var value_79 = rh.trimResponseXMLArray(arg1_75, "media.albums", "alpha");
      res_27.send(value_79);
    }).catch(function (error_22) {
      res_27.status(400).send({
        error: error_22.message
      });
    });
  });
  router.get("/:id([0-9]+)/media/albums/:albumId", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_28, res_28) {
    var value_80 = rh.stringToBoolean(req_28.query.INCLUDEIMAGE);
    var value_81 = rh.stringToBoolean(req_28.query.SONGSONLY);
    var number_3 = Number(req_28.params.albumId);
    dsdc(req_28.locals.deviceId, "GET_MEDIA_INFO", {
      mediaid: number_3,
      type: "ALBUM",
      getimg: value_80 ? 1 : 0
    }).then(function (arg1_76) {
      var value_82 = rh.trimResponseXMLArray(arg1_76, "media.album");
      if (value_82.songs && value_82.songs.song) value_82.songs = value_82.songs.song;
      if (!Array.isArray(value_82.songs)) value_82.songs = [value_82.songs];
      if (value_81) value_82 = value_82.songs;
      if (value_82 != "") res_28.send(value_82); else res_28.status(404).send({
        error: "album id not found"
      });
    }).catch(function (error_23) {
      res_28.status(400).send({
        error: error_23.message
      });
    });
  });
  router.post("/:id([0-9]+)/media/albums/:albumId", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_29, res_29) {
    dsdc(req_29.locals.deviceId, "SELECT_AUDIO_MEDIA", {
      mediaid: req_29.params.albumId,
      type: "ALBUM",
      deselect: "1"
    }).then(function (arg1_77) {
      res_29.send({});
    }).catch(function (error_24) {
      res_29.status(400).send({
        error: error_24.message
      });
    });
  });
  router.post("/:id([0-9]+)/media/albums/song/:songId", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_30, res_30) {
    dsdc(req_30.locals.deviceId, "SELECT_AUDIO_MEDIA", {
      mediaid: req_30.params.songId,
      type: "SONG",
      deselect: "1"
    }).then(function (arg1_78) {
      res_30.send({});
    }).catch(function (error_25) {
      res_30.status(400).send({
        error: error_25.message
      });
    });
  });
  router.post("/:id([0-9]+)/media/albums/playlists/:playlistId", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_31, res_31) {
    dsdc(req_31.locals.deviceId, "SELECT_AUDIO_MEDIA", {
      mediaid: req_31.params.playlistId,
      type: "PLAYLIST",
      deselect: "1"
    }).then(function (arg1_79) {
      res_31.send({});
    }).catch(function (error_26) {
      res_31.status(400).send({
        error: error_26.message
      });
    });
  });
  router.post("/:id([0-9]+)/media/albums/artists/songs", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_32, res_32) {
    var derefValue = rh.getDerefValue("artistName", req_32.body);
    if (!derefValue) {
      res_32.status(400).send({
        error: "Must supply artistName in body"
      });
    }
    dsdc(100002, "QUEUE_ALL", {
      ROOM_ID: req_32.locals.deviceId,
      ARTIST: req_32.params.artist,
      PLAY_NOW: 1,
      PLAY_NEXT: 1
    }).then(function (arg1_80) {
      var queueid_2 = rh.parser.toJson(arg1_80, {
        sanitize: false,
        object: true
      }).c4soap.queueid;
      return dsdc(req_32.locals.deviceId, "SELECT_AUDIO_DEVICE", {
        deviceid: 100002,
        devicegroup: "listen",
        type: "PLAYLIST",
        queueid: queueid_2,
        deselect: "1"
      });
    }).then(function (arg1_81) {
      res_32.send({});
    }).catch(function (error_27) {
      res_32.status(400).send({
        error: error_27.message
      });
    });
  });
  function helper_18(arg1_82, arg2_11) {
    if (arg2_11.length > 0) return dsdc(arg1_82, "GET_AUDIO_MEDIA", {
      id_list: arg2_11.join(", "),
      type: "TRACK_INFO",
      id_type: "ID_TRACKS"
    }).then(function (arg1_83) {
      var value_83 = rh.trimResponseXMLArray(arg1_83, "media.tracks", "track");
      var value_84 = _.indexBy(value_83, "song_id");
      var items_12 = [];
      _.each(arg2_11, function (arg1_84) {
        items_12.push(value_84[arg1_84]);
      });
      return Promise.resolve(items_12);
    }); else return Promise.resolve();
  }
  function helper_19(arg1_85, arg2_12) {
    return dsdc(100002, "GET_QUEUE_INFO", {
      QUEUE_ID: arg1_85
    }).then(function (arg1_86) {
      var info_2 = rh.parser.toJson(arg1_86, {
        sanitize: false,
        object: true
      }).c4soap.info;
      if (info_2.id) {
        var items_13 = [];
        var items_14 = [];
        if (info_2.songs && info_2.songs.song) items_13 = info_2.songs.song;
        if (!Array.isArray(items_13)) items_13 = [items_13];
        _.each(items_13, function (arg1_87) {
          items_14.push(arg1_87.id);
        });
        return helper_18(arg2_12, items_14).then(function (songsArg) {
          info_2.songs = songsArg;
          info_2.messageName = "RoomQueueInfo";
          return Promise.resolve(info_2);
        });
      } else return Promise.resolve();
    });
  }
  function helper_20(arg1_88, arg2_13) {
    var value_85;
    if (arg1_88 && arg1_88.queue) {
      arg1_88 = arg1_88.queue;
      if (!Array.isArray(arg1_88)) arg1_88 = [arg1_88];
      _.each(arg1_88, function (value_85Arg) {
        if (!Array.isArray(value_85Arg.rooms)) value_85Arg.rooms = [value_85Arg.rooms];
        _.each(value_85Arg.rooms, function (arg1_89) {
          if (arg1_89.id == arg2_13) {
            value_85 = value_85Arg;
          }
        });
      });
    }
    if (value_85) value_85.messageName = "queueStatus"; else return Promise.resolve();
    var items_15 = [];
    if (value_85.song) items_15.push(value_85.song.id);
    if (value_85.next) items_15.push(value_85.next.id);
    if (items_15.length > 0) {
      return helper_18(arg2_13, items_15).then(function (arg1_90) {
        if (arg1_90[0]) value_85.song = arg1_90[0];
        if (arg1_90[1]) value_85.next = arg1_90[1];
        return Promise.resolve(value_85);
      });
    } else return Promise.resolve(value_85);
  }
  function helper_21(arg1_91) {
    return dsdc(100002, "GET_QUEUE_STATUSV2", {
      ROOM_ID: arg1_91
    }).then(function (arg1_92) {
      var queues_2 = rh.parser.toJson(arg1_92, {
        sanitize: false,
        object: true
      }).c4soap.queues;
      return helper_20(queues_2, arg1_91);
    });
  }
  function helper_22(req_33, res_33, arg3_8, filterArg, arg5_2) {
    var number_4 = Number(rh.getOptionalQueryParam(req_33.query.LIMIT, undefined));
    var number_5 = Number(rh.getOptionalQueryParam(req_33.query.OFFSET, undefined));
    var value_86 = {
      type: "MOVIE",
      category: arg3_8
    };
    if (!isNaN(number_4)) value_86.limit = number_4;
    if (!isNaN(number_5)) value_86.offset = number_5;
    if (filterArg) value_86.filter = filterArg;
    dsdc(req_33.locals.deviceId, "GET_VIDEO_MEDIA", value_86).then(function (arg1_93) {
      var c4soap_2 = rh.parser.toJson(arg1_93, {
        sanitize: false,
        object: true
      }).c4soap;
      var derefValue_2 = rh.getDerefValue(arg5_2, c4soap_2, true);
      if (!isNaN(number_4) && !isNaN(number_5)) res_33.send(derefValue_2.slice(number_5, number_5 + number_4)); else res_33.send(derefValue_2);
    }).catch(function (error_28) {
      res_33.status(400).send({
        error: error_28.message
      });
    });
  }
  router.get("/:id([0-9]+)/media/movies/genres", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_34, res_34) {
    var optionalQueryParam_14 = rh.getOptionalQueryParam(req_34.query.GENRENAME, null);
    if (optionalQueryParam_14) helper_22(req_34, res_34, "genre", optionalQueryParam_14, "media.genres.genre"); else helper_22(req_34, res_34, "genre", null, "media.genres.genre");
  });
  router.get("/:id([0-9]+)/media/movies/genres/:genreName", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_35, res_35) {
    helper_22(req_35, res_35, "genre", req_35.params.genreName, "media.genres.genre");
  });
  router.get("/:id([0-9]+)/media/movies/ratings", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_36, res_36) {
    var optionalQueryParam_15 = rh.getOptionalQueryParam(req_36.query.RATINGSNAME, null);
    if (optionalQueryParam_15) helper_22(req_36, res_36, "rating", optionalQueryParam_15, "media.ratings.rating"); else helper_22(req_36, res_36, "rating", null, "media.ratings.rating");
  });
  router.get("/:id([0-9]+)/media/movies/ratings/:ratingName", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_37, res_37) {
    helper_22(req_37, res_37, "rating", req_37.params.ratingName, "media.ratings.rating");
  });
  router.get("/:id([0-9]+)/media/movies/directors", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_38, res_38) {
    var optionalQueryParam_16 = rh.getOptionalQueryParam(req_38.query.DIRECTORNAME, null);
    if (optionalQueryParam_16) helper_22(req_38, res_38, "director", optionalQueryParam_16, "media.directors.director"); else helper_22(req_38, res_38, "director", null, "media.directors.director");
  });
  router.get("/:id([0-9]+)/media/movies/directors/:directorName", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_39, res_39) {
    helper_22(req_39, res_39, "director", req_39.params.directorName, "media.directors.director");
  });
  router.get("/:id([0-9]+)/media/movies/actors", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_40, res_40) {
    var optionalQueryParam_17 = rh.getOptionalQueryParam(req_40.query.ACTORNAME, null);
    if (optionalQueryParam_17) helper_22(req_40, res_40, "actor", optionalQueryParam_17, "media.actors.actor"); else helper_22(req_40, res_40, "actor", null, "media.actors.actor");
  });
  router.get("/:id([0-9]+)/media/movies/actors/:actorName", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_41, res_41) {
    helper_22(req_41, res_41, "actor", req_41.params.ratingName, "media.actors.actor");
  });
  router.get("/:id([0-9]+)/media/movies/alpha", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_42, res_42) {
    helper_22(req_42, res_42, "MOVIE_ALPHA", req_42.params.ratingName, "media.movies.movie");
  });
  router.get("/:id([0-9]+)/media/movies/:movieId", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_43, res_43) {
    var value_87 = rh.stringToBoolean(req_43.query.INCLUDEIMAGE);
    var number_6 = Number(req_43.params.movieId);
    dsdc(req_43.locals.deviceId, "GET_MEDIA_INFO", {
      mediaid: number_6,
      type: "MOVIE",
      getimg: value_87 ? 1 : 0
    }).then(function (arg1_94) {
      var c4soap_3 = rh.parser.toJson(arg1_94, {
        sanitize: false,
        object: true
      }).c4soap;
      var derefValue_3 = rh.getDerefValue("media.movie", c4soap_3, true);
      res_43.send(derefValue_3);
    }).catch(function (error_29) {
      res_43.status(400).send({
        error: error_29.message
      });
    });
  });
  router.post("/:id([0-9]+)/media/movies/:movieId", rh.requireAuth("/director-readonly,/rooms"), helper_10, function (req_44, res_44) {
    dsdc(req_44.locals.deviceId, "SELECT_VIDEO_MEDIA", {
      type: "MOVIE",
      deselect: "1",
      mediaid: req_44.params.movieId
    }).then(function (arg1_95) {
      res_44.send({});
    }).catch(function (error_30) {
      res_44.status(400).send({
        error: error_30.message
      });
    });
  });
  ssCache.setupRoutes(router, "/navigator/screen_selection");
  itemsRoutes.addEventManagerRoutes(router, helper_10, "/:id([0-9]+)");
}
