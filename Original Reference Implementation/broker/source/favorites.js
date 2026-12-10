// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var http = require("http");
const url = require("url");
var fs = require("fs");
var sift = require("sift");
var Promise = require("bluebird");
var events = require("events");
var advancedlightingAgent = require("./advancedlightingAgent.js");
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var itemsRoutes = null;
var routesSetup = false;
var roomsConvenience = null;
var configAgentId;
var advancedLightingAgentId;
var identityAgentId;
var favoritesCache = null;
var favoritesDataToUI = {};
var favoritesVariables = {};
var favoritesDataToUIListeners = function () {};
var favoriteUsernames = {};
var usernameListeners = {};
exports = module.exports = new events.EventEmitter();
var navCache = require("./navigatorCache.js");
const stats = require("./stats.js");
var favoritesPassthroughCache = navCache.passThroughCache({
  cacheName: "favorites"
});
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  roomsConvenience = require("./roomsConvenience.js");
  function helper(arg1) {
    if (arg1.data) {
      favoritesDataToUIListeners(arg1);
    }
  }
  function helper_2(arg1_2) {
    logger.info("IdentityUI:" + JSON.stringify(arg1_2.data));
    var value_2;
    if (arg1_2.data && arg1_2.data.favorites_cleared) {
      value_2 = arg1_2.data.favorites_cleared;
      var username_2 = value_2.username;
      var email_2 = value_2.email;
      logger.info("IdentityUI - Favorites Cleared for " + username_2 + ": " + email_2);
      cacheFavorites();
    }
    if (arg1_2.data && arg1_2.data.database_restored) {
      logger.info("IdentityUI - Identity Database Restored");
      cacheFavorites();
    }
    if (arg1_2.data && arg1_2.data.favorites_changed) {
      value_2 = arg1_2.data.favorites_changed;
      if (favoritesCache) {
        cacheFavorites(value_2.username, value_2.location_id);
      }
    }
  }
  function helper_3(arg1_3, arg2) {
    if (arg1_3.type == "light") {
      if (arg2.idvariable == 1000) helper_5(arg1_3, "on", arg2.value); else if (arg2.idvariable == 1001) helper_5(arg1_3, "on", arg2.value > 0 ? 1 : 0); else {
        helper_6(arg1_3);
      }
    } else if (arg1_3.type == "fan") {
      helper_5(arg1_3, "on", arg2.value);
    } else if (arg1_3.type == "shade") {
      helper_5(arg1_3, "level", arg2.value);
    } else if (arg1_3.type == "contactrelay") {
      if (arg2.idvariable == 1000) helper_5(arg1_3, "closed", arg2.value);
      if (arg2.idvariable == 1002) helper_5(arg1_3, "verified", arg2.value);
    } else if (arg1_3.type == "security-partition") {
      if (arg2.idvariable == 1007) helper_5(arg1_3, "partition_state", arg2.value); else if (arg2.idvariable == 1010) helper_5(arg1_3, "open_zones_count", arg2.value);
    } else if (arg1_3.type == "thermostat") {
      if (arg2.idvariable == 1104) helper_5(arg1_3, "hvac_mode", arg2.value);
      if (arg2.idvariable == 1107) helper_5(arg1_3, "hvac_state", arg2.value); else if (arg2.idvariable == 1130) helper_5(arg1_3, "temperature_f", arg2.value); else if (arg2.idvariable == 1131) helper_5(arg1_3, "temperature_c", arg2.value); else if (arg2.idvariable == 1100) helper_5(arg1_3, "scale", arg2.value);
    } else if (arg1_3.type == "uibutton") {
      if (arg1_3.state.hasOwnProperty("icon_state")) helper_5(arg1_3, "icon_state", arg2.value);
    }
  }
  function helper_4(arg1_4) {
    if (!favoritesCache) return;
    var value_3 = favoritesVariables[arg1_4.iddevice + ":" + arg1_4.idvariable];
    if (value_3) {
      var keys_2 = Object.keys(value_3);
      for (var value_4 = 0; value_4 < keys_2.length; value_4++) {
        helper_3(value_3[keys_2[value_4]], arg1_4);
      }
    }
  }
  function helper_5(arg1_5, arg2_2, arg3) {
    if (!arg1_5.state) arg1_5.state = {};
    if (arg1_5.state[arg2_2] != arg3) {
      arg1_5.state[arg2_2] = arg3;
      exports.emit("favorite_state_changed:" + arg1_5.username, JSON.parse(JSON.stringify(arg1_5)));
    }
  }
  function helper_6(arg1_6) {
    let value_5 = JSON.parse(JSON.stringify(arg1_6.state));
    loadUpColorData(arg1_6);
    if (rh.compareObjects(arg1_6.state, value_5).length > 0) {
      exports.emit("favorite_state_changed:" + arg1_6.username, JSON.parse(JSON.stringify(arg1_6)));
    }
  }
  favoritesDataToUIListeners = function (arg1_7) {
    if (!favoritesCache) return;
    var value_6;
    var value_7;
    if (arg1_7.iddevice == advancedLightingAgentId && arg1_7.data.scene_state_change) {
      value_7 = favoritesDataToUI["light-scene:" + arg1_7.data.scene_state_change.scene_id];
      if (value_7) {
        value_6 = Object.keys(value_7);
        for (let value_10 = 0; value_10 < value_6.length; value_10++) {
          helper_5(value_7[value_6[value_10]], "is_active", arg1_7.data.scene_state_change.active);
        }
      }
    }
    var value_8 = director.ItemTableIndexedByDevice[arg1_7.iddevice];
    if (value_8 && value_8.proxy == "uibutton") {
      if (arg1_7.data && arg1_7.data.hasOwnProperty("icon")) {
        value_7 = favoritesDataToUI[arg1_7.iddevice + ":icon"];
        if (value_7) {
          value_6 = Object.keys(value_7);
          for (let value_11 = 0; value_11 < value_6.length; value_11++) {
            helper_5(value_7[value_6[value_11]], "icon", arg1_7.data.icon);
          }
        }
      }
      if (arg1_7.data && arg1_7.data.hasOwnProperty("icon_description")) {
        value_7 = favoritesDataToUI[arg1_7.iddevice + ":icon_description"];
        if (value_7) {
          value_6 = Object.keys(value_7);
          for (let value_12 = 0; value_12 < value_6.length; value_12++) {
            helper_5(value_7[value_6[value_12]], "icon_description", arg1_7.data.icon_description);
          }
        }
      }
      if (arg1_7.data && arg1_7.data.hasOwnProperty("url")) {
        value_7 = favoritesDataToUI[arg1_7.iddevice + ":url"];
        if (value_7) {
          value_6 = Object.keys(value_7);
          for (let value_13 = 0; value_13 < value_6.length; value_13++) {
            helper_5(value_7[value_6[value_13]], "url", arg1_7.data.url);
          }
        }
      }
    }
    if (value_8 && value_8.proxy == "blind" && arg1_7.data && arg1_7.data.moving) {
      value_7 = favoritesDataToUI[arg1_7.iddevice];
      if (value_7) {
        value_6 = Object.keys(value_7);
        for (let value_14 = 0; value_14 < value_6.length; value_14++) {
          helper_5(value_7[value_6[value_14]], "motion", "moving");
        }
      }
    }
    if (value_8 && value_8.proxy == "blind" && arg1_7.data && arg1_7.data.stopped) {
      value_7 = favoritesDataToUI[arg1_7.iddevice];
      if (value_7) {
        value_6 = Object.keys(value_7);
        for (var value_9 = 0; value_9 < value_6.length; value_9++) {
          helper_5(value_7[value_6[value_9]], "motion", "stopped");
        }
      }
    }
  };
  director.on("bOnItemDataChanged", function (arg1_8) {
    if (favoritesDataToUI[arg1_8.id]) {
      var value_15 = favoritesDataToUI[arg1_8.id];
      if (value_15) {
        var keys_3 = Object.keys(value_15);
        for (var value_16 = 0; value_16 < keys_3.length; value_16++) {
          var value_17 = value_15[keys_3[value_16]];
          if (value_17.type == "shade") {
            return getBlindState(value_17.state.device_id).then(function (blind_setupArg) {
              var value_18 = rh.compareObjects(value_17.setup.blind_setup, blind_setupArg);
              if (value_18.length > 0) {
                value_17.setup.blind_setup = blind_setupArg;
                exports.emit("favorite_state_changed:" + value_17.username, value_17);
              }
            });
          }
        }
      }
    }
  });
  function helper_7() {
    if (director.listeners("OnVariableChanged").indexOf(helper_4) == -1) {
      director.on("OnVariableChanged", helper_4);
    }
  }
  director.on("bProjectNew", function (arg1_9) {
    logger.info("Project new - Favorites Cache Cleared");
    cacheFavorites();
  });
  director.on("bProjectLoaded", function (arg1_10) {
    logger.info("Project Loaded - Favorites Cache Cleared");
    cacheFavorites();
  });
  director.on("bProjectVersionChanged", function (arg1_11) {
    logger.info("Project version change received - Favorites Cache Cleared");
    cacheFavorites();
  });
  function helper_8() {
    var value_19 = director.Items.projectItems.find({
      control: "control4_agent_adv_lighting"
    })[0];
    if (value_19) {
      advancedLightingAgentId = value_19.id;
      director.removeOnDataToUIListener(advancedLightingAgentId, helper);
      director.onDataToUI(advancedLightingAgentId, helper);
    }
    var value_19 = director.Items.projectItems.find({
      control: "control4_agent_identity"
    })[0];
    if (value_19) {
      identityAgentId = value_19.id;
      director.removeOnDataToUIListener(identityAgentId, helper_2);
      director.onDataToUI(identityAgentId, helper_2);
    }
    var value_19 = director.Items.projectItems.find({
      control: "control4_agent_uiconfiguration"
    })[0];
    if (value_19) {
      configAgentId = value_19.id;
    }
    helper_7();
  }
  director.on("bProjectParsedByBroker", helper_8);
  if (!routesSetup) {
    setupRoutes();
    helper_8();
    routesSetup = true;
  }
  return router;
};
function getFavoritesCache(arg1_12) {
  if (usernameListeners[arg1_12] && usernameListeners[arg1_12].cacheFavoritesPromise) {
    return usernameListeners[arg1_12].cacheFavoritesPromise.then(function () {
      return usernameListeners[arg1_12].favoritesCache;
    });
  } else {
    return cacheFavorites(arg1_12).then(function () {
      return usernameListeners[arg1_12].favoritesCache;
    });
  }
}
function getFavorites(arg1_13, locationIdArg, USERNAMEArg) {
  var value_20 = {
    LOCATION_ID: locationIdArg
  };
  if (typeof USERNAMEArg != "undefined") value_20.USERNAME = USERNAMEArg;
  return director.sendDeviceCommandPromise(arg1_13, "GET_FAVORITES_STATE", value_20).then(function (arg1_14) {
    var favorites_state_2 = rh.parser.toJson(arg1_14, {
      sanitize: false,
      object: true,
      coerce: true
    }).c4soap.favorites_state;
    if (favorites_state_2 && favorites_state_2.favorite) favorites_state_2 = favorites_state_2.favorite;
    if (!favorites_state_2) favorites_state_2 = [];
    if (!Array.isArray(favorites_state_2)) favorites_state_2 = [favorites_state_2];
    var items = [];
    for (var value_21 = 0; value_21 < favorites_state_2.length; value_21++) {
      favorites_state_2[value_21].locationId = locationIdArg;
      favorites_state_2[value_21].username = USERNAMEArg;
      favorites_state_2[value_21].order = value_21;
      items.push(favorites_state_2[value_21]);
    }
    return items;
  });
}
function getAllFavorites(arg1_15, USERNAMEArg_2) {
  var value_22 = {};
  if (typeof USERNAMEArg_2 != "undefined") value_22.USERNAME = USERNAMEArg_2;
  return director.sendDeviceCommandPromise(arg1_15, "GET_ALL_ROOM_FAVORITES_STATE", value_22).then(function (arg1_16) {
    var rooms_2 = rh.parser.toJson(arg1_16, {
      sanitize: false,
      object: true,
      coerce: true
    }).c4soap.rooms;
    if (rooms_2 && rooms_2.room) rooms_2 = rooms_2.room;
    if (!rooms_2) rooms_2 = [];
    if (!Array.isArray(rooms_2)) rooms_2 = [rooms_2];
    var items_2 = [];
    for (var value_23 = 0; value_23 < rooms_2.length; value_23++) {
      var value_24 = rooms_2[value_23];
      var items_3 = [];
      var room_id_2 = value_24.room_id;
      if (value_24.favorites_state && value_24.favorites_state.favorite) items_3 = value_24.favorites_state.favorite;
      if (value_24.favorites_state && value_24.favorites_state.favorites && value_24.favorites_state.favorites.favorite) items_3 = value_24.favorites_state.favorites.favorite;
      if (!items_3) items_3 = [];
      if (!Array.isArray(items_3)) items_3 = [items_3];
      for (var value_25 = 0; value_25 < items_3.length; value_25++) {
        var value_26 = items_3[value_25];
        value_26.locationId = room_id_2;
        value_26.username = USERNAMEArg_2;
        value_26.order = items_2.length;
        items_2.push(value_26);
      }
    }
    return items_2;
  });
}
var curUIButtonListeners = [];
function ensureUIButtonListeners() {
  return Promise.resolve().then(function () {
    for (var value_27 = 0; value_27 < curUIButtonListeners.length; value_27++) {
      director.removeOnDataToUIListener(curUIButtonListeners[value_27], uiButtonDataToUIListener);
    }
    var items_4 = [];
    _.each(favoritesCache, function (arg1_17) {
      if (arg1_17.type == "uibutton" || arg1_17.type == "shade") {
        if (arg1_17.state && arg1_17.state.device_id) {
          items_4.push(arg1_17.state.device_id);
          director.onDataToUI(arg1_17.state.device_id, uiButtonDataToUIListener);
        }
      }
    });
    curUIButtonListeners = items_4;
  });
}
function uiButtonDataToUIListener(arg1_18) {
  logger.info("UIButtonDataToUI:" + JSON.stringify(arg1_18.data));
  if (arg1_18.data) {
    favoritesDataToUIListeners(arg1_18);
  }
}
function EarlyFavoritesError() {
  this.message = "Attempting to retrieve favorites before project variables are finished parsing.";
  this.name = "EarlyFavoritesError";
}
util.inherits(EarlyFavoritesError, Error);
function cacheFavorites(arg1_19, arg2_3) {
  var RoomList_2 = director.RoomList;
  var value_28 = false;
  var value_29 = false;
  var keys_4 = Object.keys(usernameListeners);
  if (typeof arg1_19 != "undefined") {
    if (!usernameListeners[arg1_19]) {
      keys_4 = [arg1_19];
    }
    if (!usernameListeners[arg1_19]) usernameListeners[arg1_19] = {};
    value_28 = true;
  }
  var items_5 = [];
  var items_6 = [];
  for (var value_30 of keys_4) {
    var items_7 = [];
    if (!usernameListeners[value_30]) usernameListeners[value_30] = {};
    var value_31;
    if (value_29) {
      value_31 = Promise.each(RoomList_2, function (arg1_20) {
        return getFavorites(configAgentId, arg1_20, value_30).then(function (arg1_21) {
          items_7.push.apply(items_7, arg1_21);
        });
      });
    } else {
      value_31 = Promise.try(function () {
        return getAllFavorites(configAgentId, value_30).then(function (items_7Arg) {
          items_7 = items_7Arg;
        });
      });
    }
    usernameListeners[value_30].cacheFavoritesPromise = value_31.then(function () {
      items_5.push.apply(items_5, items_7);
      if (value_29) {
        var favoritesCache_2 = usernameListeners[value_30].favoritesCache;
        if (favoritesCache_2) {
          for (var value_32 = 0; value_32 < favoritesCache_2.length; value_32++) {
            var value_33 = favoritesCache_2[value_32];
            if (value_33.locationId != arg2_3) items_7.push(value_33);
          }
        }
      }
      usernameListeners[value_30].favoritesCache = items_7;
      return Promise.resolve(items_7);
    }).catch(function (error_2) {
      delete usernameListeners[value_30];
      logger.error("cachefavorites: " + error_2.message + " : " + error_2.stack);
      stats.sendJsonText("cachefavorites", JSON.stringify(error_2.message + " : " + error_2.stack), "o");
    });
    items_6.push(usernameListeners[value_30].cacheFavoritesPromise);
  }
  return Promise.all(items_6).then(function () {
    return Promise.map(keys_4, function (arg1_22) {
      return usernameListeners[arg1_22].cacheFavoritesPromise;
    }).then(function () {
      if (value_28 && favoritesCache) {
        for (var value_34 of favoritesCache) {
          if (value_34.username != arg1_19) {
            items_5.push(value_34);
          }
        }
      }
      return rebuildListenerIndexes();
    }).then(function () {
      favoritesCache = items_5;
      return ensureUIButtonListeners().then(function () {
        return syncFavoritesInitialValues().then(function () {
          logger.info("Done Caching room favorites.");
          for (var value_35 of keys_4) {
            exports.emit("cacheFavorites:" + value_35, usernameListeners[value_35].favoritesCache);
          }
          return Promise.resolve(favoritesCache);
        });
      });
    }).catch(EarlyFavoritesError, function (error_3) {
      for (let value_36 of keys_4) {
        delete usernameListeners[value_36];
      }
      logger.warn("Tried to get favorites before initial values are available.  Aborting.");
    }).catch(function (error_4) {
      for (let value_37 of keys_4) {
        delete usernameListeners[value_37];
      }
      logger.error("buildfavoritescache: " + error_4.message + " : " + error_4.stack);
      stats.sendJsonText("buildfavoritescache", JSON.stringify(error_4.message + " : " + error_4.stack), "o");
    });
  });
}
function rebuildListenerIndexes() {
  var value_38 = {};
  var value_39 = {};
  var keys_5 = Object.keys(usernameListeners);
  return Promise.map(keys_5, function (arg1_23) {
    if (!usernameListeners[arg1_23]) {
      return;
    }
    var favoritesCache_3 = usernameListeners[arg1_23].favoritesCache;
    if (!favoritesCache_3) {
      return;
    }
    var callback = function (arg1_24, arg2_4) {
      if (typeof value_38[arg1_24] == "undefined") {
        value_38[arg1_24] = {};
        value_38[arg1_24][arg2_4.id + ":" + arg1_23] = arg2_4;
      } else value_38[arg1_24][arg2_4.id + ":" + arg1_23] = arg2_4;
    };
    var callback_2 = function (arg1_25, arg2_5) {
      if (typeof value_39[arg1_25] == "undefined") {
        value_39[arg1_25] = {};
        value_39[arg1_25][arg2_5.id + ":" + arg1_23] = arg2_5;
      } else value_39[arg1_25][arg2_5.id + ":" + arg1_23] = arg2_5;
    };
    for (var value_40 of favoritesCache_3) {
      if (value_40.state) {
        var device_id_2 = value_40.state.device_id;
        if (value_40.type == "light") {
          callback(device_id_2 + ":1000", value_40);
          callback(device_id_2 + ":1001", value_40);
          callback(device_id_2 + ":6661", value_40);
          callback(device_id_2 + ":1201", value_40);
          callback(device_id_2 + ":1203", value_40);
          callback(device_id_2 + ":1204", value_40);
          callback(device_id_2 + ":1202", value_40);
          callback(device_id_2 + ":1300", value_40);
        } else if (value_40.type == "fan") {
          callback(device_id_2 + ":1000", value_40);
        } else if (value_40.type == "shade") {
          callback(device_id_2 + ":1004", value_40);
          callback_2(device_id_2, value_40);
        } else if (value_40.type == "contactrelay") {
          callback(device_id_2 + ":1000", value_40);
          callback(device_id_2 + ":1002", value_40);
        } else if (value_40.type == "security-partition") {
          callback(device_id_2 + ":1007", value_40);
          callback(device_id_2 + ":1010", value_40);
        } else if (value_40.type == "thermostat") {
          callback(device_id_2 + ":1104", value_40);
          callback(device_id_2 + ":1107", value_40);
          callback(device_id_2 + ":1130", value_40);
          callback(device_id_2 + ":1131", value_40);
          callback(device_id_2 + ":1100", value_40);
        } else if (value_40.type == "uibutton") {
          callback_2(device_id_2 + ":icon", value_40);
          callback_2(device_id_2 + ":icon_description", value_40);
          callback_2(device_id_2 + ":url", value_40);
        }
      }
      if (value_40.type == "light-scene") {
        var value_41 = value_40.path.split("/");
        value_41 = value_41[value_41.length - 1];
        callback_2("light-scene:" + value_41, value_40);
      }
    }
  }).then(function () {
    favoritesVariables = value_38;
    favoritesDataToUI = value_39;
  });
}
function stopListeningToUserFavorites(arg1_26) {
  delete usernameListeners[arg1_26];
}
function cleanUpFavorites() {
  favoritesCache = null;
  favoritesDataToUI = {};
  favoritesVariables = {};
}
function GetValue(arg1_27) {
  if (arg1_27) return arg1_27.value; else throw new EarlyFavoritesError();
}
function loadUpColorData(arg1_28) {
  let value_42 = director.VariablesTableIndexed[arg1_28.state.device_id + ":" + 6661];
  if (value_42 && value_42.value) {
    value_42 = value_42.value.DynamicCapabilities;
    if (value_42.hasOwnProperty("has_extras")) arg1_28.state.has_extras = value_42.has_extras;
    if (value_42.hasOwnProperty("dimmer")) arg1_28.state.dimmer = value_42.dimmer;
    if (value_42.supports_color || value_42.supports_color_correlated_temperature) {
      let value_43 = {};
      value_43.mode = GetValue(director.VariablesTableIndexed[arg1_28.state.device_id + ":" + 1201]) == 0 ? "full" : "CCT";
      if (value_43.mode == "full") {
        value_43.hue = GetValue(director.VariablesTableIndexed[arg1_28.state.device_id + ":" + 1203]);
        value_43.saturation = GetValue(director.VariablesTableIndexed[arg1_28.state.device_id + ":" + 1204]);
      }
      if (value_43.mode == "CCT") {
        value_43.temperature = GetValue(director.VariablesTableIndexed[arg1_28.state.device_id + ":" + 1202]);
      }
      let value_44 = director.VariablesTableIndexed[arg1_28.state.device_id + ":" + 1300];
      if (value_44 && value_44.value && value_44.value.colors) {
        let color_2 = value_44.value.colors.color;
        if (!Array.isArray(color_2)) color_2 = [color_2];
        value_43.has_presets = color_2.length > 0;
      }
      arg1_28.state.color = value_43;
    }
  }
}
function syncFavoritesInitialValues() {
  return Promise.each(favoritesCache, function (arg1_29) {
    if (arg1_29.type == "light-scene") {
      var value_45 = arg1_29.path.split("/");
      value_45 = value_45[value_45.length - 1];
      return advancedlightingAgent.getScene(advancedLightingAgentId, Number(value_45)).then(function (arg1_30) {
        if (!arg1_29.state) arg1_29.state = {};
        arg1_29.state.is_active = arg1_30.is_active;
      });
    } else if (arg1_29.type == "light" && arg1_29.state) {
      try {
        arg1_29.state.on = GetValue(director.VariablesTableIndexed[arg1_29.state.device_id + ":" + 1000]);
      } catch (error_5) {
        arg1_29.state.on = GetValue(director.VariablesTableIndexed[arg1_29.state.device_id + ":" + 1001]) > 0 ? 1 : 0;
      }
      loadUpColorData(arg1_29);
    } else if (arg1_29.type == "fan" && arg1_29.state) {
      arg1_29.state.on = GetValue(director.VariablesTableIndexed[arg1_29.state.device_id + ":" + 1000]);
    } else if (arg1_29.type == "shade" && arg1_29.state) {
      arg1_29.state.level = Number(GetValue(director.VariablesTableIndexed[arg1_29.state.device_id + ":" + 1004]));
      return getBlindState(arg1_29.state.device_id).then(function (blind_setupArg_2) {
        arg1_29.setup.blind_setup = blind_setupArg_2;
      });
    } else if (arg1_29.type == "contactrelay" && arg1_29.state) {
      arg1_29.state.closed = GetValue(director.VariablesTableIndexed[arg1_29.state.device_id + ":" + 1000]);
      arg1_29.state.verified = GetValue(director.VariablesTableIndexed[arg1_29.state.device_id + ":" + 1002]);
    } else if (arg1_29.type == "security-partition" && arg1_29.state) {
      arg1_29.state.partition_state = GetValue(director.VariablesTableIndexed[arg1_29.state.device_id + ":" + 1007]);
      arg1_29.state.open_zones_count = GetValue(director.VariablesTableIndexed[arg1_29.state.device_id + ":" + 1010]);
    } else if (arg1_29.type == "thermostat" && arg1_29.state) {
      arg1_29.state.hvac_mode = GetValue(director.VariablesTableIndexed[arg1_29.state.device_id + ":" + 1104]);
      arg1_29.state.hvac_state = GetValue(director.VariablesTableIndexed[arg1_29.state.device_id + ":" + 1107]);
      arg1_29.state.temperature_f = GetValue(director.VariablesTableIndexed[arg1_29.state.device_id + ":" + 1130]);
      arg1_29.state.temperature_c = GetValue(director.VariablesTableIndexed[arg1_29.state.device_id + ":" + 1131]);
      arg1_29.state.scale = GetValue(director.VariablesTableIndexed[arg1_29.state.device_id + ":" + 1100]);
    } else if (arg1_29.type == "uibutton" && arg1_29.state) {
      return getUIButtonState(arg1_29.state.device_id).then(function (arg1_31) {
        arg1_29.state.icon = arg1_31.icon;
        arg1_29.state.icon_description = arg1_31.icon_description;
        arg1_29.state.url = arg1_31.url;
        delete arg1_29.state.state;
      });
    }
  });
}
function trimResponse(arg1_32, arg2_6, arg3_2) {
  return director.sendDeviceCommandPromise(arg1_32, arg2_6, {}).then(function (arg1_33) {
    var value_46 = rh.trimResponseXMLArray(arg1_33, arg3_2);
    return value_46;
  });
}
function getBlindState(arg1_34) {
  return trimResponse(arg1_34, "GET_SETUP", "blind_setup");
}
function getUIButtonState(arg1_35) {
  return trimResponse(arg1_35, "GetState", "state");
}
function checkAgent(arg1_36, arg2_7, arg3_3) {
  if (!arg1_36.locals) arg1_36.locals = {};
  if (!configAgentId) {
    arg2_7.status(404).send({
      error: "No ui configuration agent present."
    });
    return;
  }
  arg1_36.locals.deviceId = configAgentId;
  arg3_3();
}
function setupRoutes() {
  router.get("", checkAgent, rh.parseQ, rh.requireAuth("/director-readonly"), function (req_2, res_2) {
    var fl_2 = req_2.locals.fl;
    var value_47 = req_2.baseUrl + req_2.path + JSON.stringify(_.omit(req_2.query, ["SUBSCRIPTIONCLIENT", "JWT"]));
    var value_48;
    if (req_2.locals.q) {
      value_48 = {};
      _.map(req_2.locals.q, function (arg1_37, arg2_8) {
        if (["type", "room_id", "active"].indexOf(arg2_8) != -1) {
          value_48[arg2_8] = arg1_37;
        }
      });
    }
    var value_49 = req_2.query.USERNAME || "primaryuser";
    var value_50;
    getFavoritesCache(value_49).then(function (arg1_38) {
      if (req_2.query.SUBSCRIPTIONCLIENT) {
        favoritesPassthroughCache.start({
          cacheKey: value_47,
          req: req_2,
          res: res_2,
          setupRouteListeners: function (arg1_39) {
            var items_8 = [];
            var value_51 = _.throttle(function () {
              if (items_8.length > 0) {
                var items_8_2 = items_8;
                items_8 = [];
                arg1_39({
                  favorite_state_changed: items_8_2
                });
              }
            }, 200, {
              leading: true,
              trailing: true
            });
            value_50 = function (arg1_40) {
              var value_52 = _.clone([arg1_40]);
              if (req_2.locals.q) {
                value_52 = rh.loadQ(req_2.locals.q, value_52);
              }
              if (value_52.length > 0) {
                var value_52_2 = value_52;
                if (fl_2 && Array.isArray(fl_2) && fl_2.length > 0) value_52_2 = rh.filterItems(value_52_2, fl_2, false);
                items_8.push(value_52_2[0]);
                value_51();
              }
            };
            exports.on("favorite_state_changed:" + value_49, value_50);
            var items_9 = [];
            var callback_3 = function () {
              return getFavoritesCache(value_49).then(function (arg1_41) {
                if (req_2.locals.q) {
                  arg1_41 = rh.loadQ(req_2.locals.q, arg1_41);
                }
                var value_53 = rh.compareObjects(items_9, arg1_41);
                items_9 = _.cloneDeep(arg1_41);
                if (value_53.length > 0) {
                  var arg1_41_2 = arg1_41;
                  if (fl_2 && Array.isArray(fl_2) && fl_2.length > 0) arg1_41_2 = rh.filterItems(arg1_41_2, fl_2, false);
                  return Promise.resolve({
                    favorites: _.sortBy(arg1_41_2, "order").map(function (arg1_42) {
                      return _.omit(arg1_42, "order");
                    })
                  });
                }
              }).then(function (arg1_43) {
                arg1_39(arg1_43);
              });
            };
            exports.on("cacheFavorites:" + value_49, callback_3);
            var callback_4 = function () {
              if (exports.listeners("favorite_state_changed:" + value_49).length == 1) {
                if (usernameListeners[value_49]) usernameListeners[value_49].favoritesCache = [];
                if (favoritesCache) {
                  for (var value_54 = favoritesCache.length - 1; value_54 >= 0; value_54--) {
                    if (favoritesCache[value_54].username == value_49) {
                      favoritesCache.splice(value_54, 1);
                    }
                  }
                  if (Array.isArray(favoritesCache) && favoritesCache.length == 0) favoritesCache = null;
                }
                rebuildListenerIndexes();
                delete usernameListeners[value_49];
              }
              if (value_50) {
                exports.removeListener("favorite_state_changed:" + value_49, value_50);
              }
              if (callback_3) {
                exports.removeListener("cacheFavorites:" + value_49, callback_3);
              }
            };
            return callback_4;
          },
          initCallback: function (arg1_44) {
            return getFavoritesCache(value_49).then(function (arg1_45) {
              if (req_2.locals.q) {
                arg1_45 = rh.loadQ(req_2.locals.q, arg1_45);
              }
              var arg1_45_2 = arg1_45;
              if (fl_2 && Array.isArray(fl_2) && fl_2.length > 0) arg1_45_2 = rh.filterItems(arg1_45_2, fl_2, false);
              return Promise.resolve({
                favorites: _.sortBy(arg1_45_2, "order").map(function (arg1_46) {
                  return _.omit(arg1_46, "order");
                })
              });
            }).then(function (arg1_47) {
              arg1_44(arg1_47);
            });
          }
        });
      } else {
        return getFavoritesCache(value_49).then(function (arg1_48) {
          if (req_2.locals.q) {
            arg1_48 = rh.loadQ(req_2.locals.q, arg1_48);
          }
          var arg1_48_2 = arg1_48;
          if (fl_2 && Array.isArray(fl_2) && fl_2.length > 0) arg1_48_2 = rh.filterItems(arg1_48_2, fl_2, false);
          res_2.send({
            favorites: _.sortBy(arg1_48_2, "order").map(function (arg1_49) {
              return _.omit(arg1_49, "order");
            })
          });
        });
      }
    }).catch(function (error_6) {
      res_2.status(400).send({
        error: error_6.message
      });
    });
  });
  router.get("/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
}
