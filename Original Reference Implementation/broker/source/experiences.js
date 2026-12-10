// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var http = require("http");
var fs = require("fs");
var sift = require("sift");
var Promise = require("bluebird");
var events = require("events");
var advancedlightingAgent = require("./advancedlightingAgent.js");
var stats = require("./stats");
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
var cacheContainer = {};
var navCache = require("./navigatorCache.js");
var experiencesPassThroughCache = navCache.passThroughCache({
  cacheName: "experiences"
});
exports = module.exports = new events.EventEmitter();
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  roomsConvenience = require("./roomsConvenience.js");
  var value = _.throttle(function () {
    cacheExperiences();
  }, 5000, {
    leading: false,
    trailing: true
  });
  var value_2 = _.throttle(function () {
    cacheExperiences();
  }, 1000, {
    leading: false,
    trailing: true
  });
  function helper(arg1) {
    if (arg1.data) {
      if (arg1.data.adv_scene_added || arg1.data.adv_scene_modified || arg1.data.adv_scene_delete) {
        value();
      }
    }
  }
  function helper_2(arg1_2) {
    if (arg1_2.data && arg1_2.data.active_state_changed) {
      var active_state_changed_2 = arg1_2.data.active_state_changed;
      getExperienceCache().then(function (arg1_3) {
        var value_4 = arg1_3[active_state_changed_2.room_id + ":" + active_state_changed_2.type];
        if (typeof value_4 !== "undefined") {
          value_4.active = active_state_changed_2.active;
          exports.emit("activeStateChanged", active_state_changed_2);
        } else {
          cacheContainer = {};
          cacheExperiences();
          stats.sendJsonText("experienceRoomMissing", JSON.stringify({
            experienceCache: arg1_3,
            outEvt: arg1_2
          }));
        }
      });
    }
    let value_3;
    if (arg1_2.data.rooms && arg1_2.data.rooms.room) value_3 = arg1_2.data.rooms.room;
    if (!value_3 && arg1_2.data.room) value_3 = [arg1_2.data.room];
    if (Array.isArray(value_3)) {
      getExperienceCache().then(function (arg1_4) {
        for (let value_5 of value_3) {
          let room_id_2 = value_5.room_id;
          let experience_2 = value_5.experiences.experience;
          if (!Array.isArray(experience_2)) experience_2 = [experience_2];
          for (let value_6 of experience_2) {
            if (value_6) {
              value_6.room_id = room_id_2;
              value_6.username = "primaryuser";
              let value_7 = value_6.room_id + ":" + value_6.type;
              arg1_4[value_7] = value_6;
            }
          }
        }
        exports.emit("cacheExperiences", arg1_4);
      });
    }
  }
  function helper_3(arg1_5) {
    if (arg1_5.data.scenes_visible || arg1_5.data.scenes_hidden) {
      value_2();
    }
  }
  roomsConvenience.on("sceneVisibilityChanged", helper_3);
  function helper_4() {
    var value_8 = director.Items.projectItems.find({
      control: "control4_agent_adv_lighting"
    })[0];
    if (value_8) {
      advancedLightingAgentId = value_8.id;
      director.removeOnDataToUIListener(advancedLightingAgentId, helper);
      director.onDataToUI(advancedLightingAgentId, helper);
    }
    var value_8 = director.Items.projectItems.find({
      control: "control4_agent_uiconfiguration"
    })[0];
    if (value_8) {
      configAgentId = value_8.id;
      director.removeOnDataToUIListener(configAgentId, helper_2);
      director.onDataToUI(configAgentId, helper_2);
    }
  }
  director.on("bProjectParsedByBroker", helper_4);
  if (!routesSetup) {
    helper_4();
    setupRoutes();
    routesSetup = true;
  }
  director.on("OnProjectClear", function () {
    cacheContainer = {};
  });
  director.on("bProjectNew", function (arg1_6) {
    logger.info("Project new received - re-fetching experiences cache.");
    cacheExperiences();
  });
  director.on("bProjectLoaded", function (arg1_7) {
    logger.info("Project loaded received - re-fetching experiences cache.");
    cacheExperiences();
  });
  let callback = function (arg1_8) {
    let value_9 = director.ItemTableIndexedByDevice[arg1_8.iddeviceconsumer];
    if (value_9 && value_9.type == 8) {
      throttledUpdateRoom(value_9.id);
    } else {
      let value_10 = director.ItemTableIndexedByDevice[arg1_8.iddeviceprovider];
      if (value_10 && value_10.type == 8) {
        throttledUpdateRoom(value_10.id);
      }
    }
  };
  director.on("OnBindingAdded", callback);
  director.on("OnBindingRemoved", callback);
  director.on("bProjectVersionChanged", function (arg1_9) {
    logger.info("Project version change received - re-fetching experiences cache.");
    cacheExperiences();
  });
  director.on("OnMediaDeviceRemoved", function (arg1_10) {
    logger.info("OnMediaDeviceRemoved received - re-fetching experiences cache.");
    removeItemFromCache(arg1_10.iddevice);
  });
  director.on("OnItemNameChanged", function (arg1_11) {
    logger.info("OnItemNameChanged received - updating experiences cache.");
    processNameChange(arg1_11);
  });
  director.on("OnMediaDeviceAdded", function (arg1_12) {
    logger.info("OnMediaDeviceAdded received - re-fetching experiences cache.");
    value_2();
  });
  director.on("bOnItemAdded", function (arg1_13) {
    if (arg1_13.itemtype == 8) {
      logger.info("Room Added - fetching experiences cache.");
      throttledUpdateRoom(arg1_13.iditem);
    }
  });
  director.on("OnItemRemoved", function (arg1_14) {
    logger.info("OnItemRemoved received - checking experiences cache.");
    removeItemFromCache(arg1_14.iditem);
  });
  setInterval(function () {
    logger.info("Resetting experiences cache for primaryuser");
    cacheContainer = {};
    cacheExperiences().then(function (arg1_15) {});
  }, 60 * 60 * 1000);
  return router;
};
function getExperienceCache() {
  if (cacheContainer && cacheContainer.cacheExperiencesPromise) {
    return cacheContainer.cacheExperiencesPromise.then(function () {
      return cacheContainer.experienceCache;
    });
  } else {
    return cacheExperiences().then(function () {
      return cacheContainer.experienceCache;
    });
  }
}
function updateRoom(arg1_16) {
  return getExperiences(configAgentId, arg1_16).then(function (arg1_17) {
    if (cacheContainer.experienceCache) {
      for (let value_11 of Object.keys(cacheContainer.experienceCache)) {
        let value_13 = cacheContainer.experienceCache[value_11];
        if (value_13.room_id == arg1_16) {
          delete cacheContainer.experienceCache[value_11];
        }
      }
      for (let value_12 of arg1_17) {
        cacheContainer.experienceCache[arg1_16 + ":" + value_12.type] = value_12;
      }
      exports.emit("roomExperiencesChanged", arg1_17);
    } else {
      logger.info("Empty cacheContainer.experienceCache");
    }
  });
}
var throttledUpdateRoom = _.debounceReduce(function (arg1_18) {
  logger.info("throttledUpdateRoom:" + JSON.stringify(arg1_18));
  var value_14 = _.uniq(arg1_18);
  for (let value_15 of value_14) {
    updateRoom(value_15);
  }
}, 5000, function (arg1_19, arg2) {
  return (arg1_19 || []).concat(arg2);
});
function removeItemFromCache(arg1_20) {
  let value_16 = _.values(cacheContainer.experienceCache);
  let items = [];
  let value_17 = false;
  for (let value_18 of value_16) {
    if (value_18.room_id == arg1_20) {
      delete cacheContainer.experienceCache[arg1_20 + ":" + value_18.type];
      value_17 = true;
    } else {
      let sources_2 = value_18.sources;
      if (sources_2) {
        if (sources_2.source) sources_2 = sources_2.source;
        if (!Array.isArray(sources_2)) sources_2 = [sources_2];
        for (let value_19 = sources_2.length - 1; value_19 >= 0; value_19--) {
          let value_20 = sources_2[value_19];
          if (value_20.id == arg1_20) {
            items.push({
              room: value_18.room_id,
              type: value_18.type
            });
            sources_2.splice(value_19, 1);
          }
        }
        if (sources_2.length == 0) {
          delete cacheContainer.experienceCache[value_18.room_id + ":" + value_18.type];
        }
      }
    }
  }
  if (value_17) {
    logger.info("Deleted a room.  Re-emitting experiences.");
    exports.emit("cacheExperiences", cacheContainer.experienceCache);
  }
  if (items.length > 0) {
    logger.info("Sources changed.  Re-emitting experiences.");
    exports.emit("cacheExperiences", cacheContainer.experienceCache);
  }
}
function processNameChange(arg1_21) {
  let iditem_2 = arg1_21.iditem;
  let value_21 = _.values(cacheContainer.experienceCache);
  let items_2 = [];
  for (let value_22 of value_21) {
    let sources_3 = value_22.sources;
    if (sources_3) {
      if (sources_3.source) sources_3 = sources_3.source;
      if (!Array.isArray(sources_3)) sources_3 = [sources_3];
      for (let value_23 = sources_3.length - 1; value_23 >= 0; value_23--) {
        let value_24 = sources_3[value_23];
        if (value_24.id == iditem_2) {
          if (value_24.name != arg1_21.name) {
            value_24.name = arg1_21.name;
            items_2.push(value_22);
          }
        }
      }
    }
  }
  if (items_2.length > 0) {
    logger.info("Sources name changed.  Re-emitting experiences.");
    exports.emit("cacheExperiences", cacheContainer.experienceCache);
  }
}
function getExperiences(arg1_22, room_idArg) {
  var value_25 = {
    ROOM_ID: room_idArg,
    INCLUDE_STATE: true
  };
  return director.sendDeviceCommandPromise(arg1_22, "GET_ROOM_EXPERIENCES", value_25).then(function (arg1_23) {
    var experiences_2 = rh.parser.toJson(arg1_23, {
      sanitize: false,
      object: true,
      coerce: true
    }).c4soap.experiences;
    if (experiences_2 && experiences_2.experience) experiences_2 = experiences_2.experience;
    if (!experiences_2) experiences_2 = [];
    if (!Array.isArray(experiences_2)) experiences_2 = [experiences_2];
    for (var value_26 = 0; value_26 < experiences_2.length; value_26++) {
      experiences_2[value_26].room_id = room_idArg;
      experiences_2[value_26].username = "primaryuser";
    }
    return experiences_2;
  });
}
function getAllExperiences(arg1_24) {
  var value_27 = {};
  return director.sendDeviceCommandPromise(arg1_24, "GET_ALL_ROOM_EXPERIENCES", value_27).then(function (arg1_25) {
    var rooms_2 = rh.parser.toJson(arg1_25, {
      sanitize: false,
      object: true,
      coerce: true
    }).c4soap.rooms;
    if (rooms_2 && rooms_2.room) rooms_2 = rooms_2.room;
    if (!rooms_2) rooms_2 = [];
    if (!Array.isArray(rooms_2)) rooms_2 = [rooms_2];
    var value_28 = {};
    for (var value_29 = 0; value_29 < rooms_2.length; value_29++) {
      var value_30 = rooms_2[value_29];
      var room_id_3 = value_30.room_id;
      if (value_30.experiences && value_30.experiences.experience) value_30 = value_30.experiences.experience;
      if (!value_30) value_30 = [];
      if (!Array.isArray(value_30)) value_30 = [value_30];
      for (let value_31 of value_30) {
        let value_32 = room_id_3 + ":" + value_31.type;
        value_31.room_id = room_id_3;
        value_31.username = "primaryuser";
        value_28[value_32] = value_31;
      }
    }
    return value_28;
  });
}
function cacheExperiences() {
  if (!cacheContainer) cacheContainer = {};
  var cacheExperiencesPromise_2 = cacheContainer.cacheExperiencesPromise;
  if (cacheContainer.cacheExperiencesPromiseInProgress) return cacheExperiencesPromise_2;
  cacheContainer.cacheExperiencesPromiseInProgress = true;
  cacheContainer.cacheExperiencesPromise = Promise.try(function () {
    return getAllExperiences(configAgentId);
  }).then(function (experienceCacheArg) {
    logger.info("Done Caching experiences for primaryuser");
    cacheContainer.experienceCache = experienceCacheArg;
    exports.emit("cacheExperiences", experienceCacheArg);
  }).catch(function (error_2) {
    cacheContainer = {};
    throw error_2;
  }).finally(function () {
    cacheContainer.cacheExperiencesPromiseInProgress = false;
  });
  return cacheContainer.cacheExperiencesPromise;
}
function checkAgent(arg1_26, arg2_2, arg3) {
  if (!configAgentId) {
    arg2_2.status(404).send({
      error: "No ui configuration agent present."
    });
    return;
  }
  if (!arg1_26.locals) {
    arg1_26.locals = {};
  }
  arg1_26.locals.deviceId = configAgentId;
  arg3();
}
function setupRoutes() {
  router.get("", checkAgent, rh.parseQ, rh.requireAuth("/director-readonly"), function (req_2, res_2) {
    var fl_2 = req_2.locals.fl;
    var value_33 = req_2.baseUrl + req_2.path + JSON.stringify(_.omit(req_2.query, ["SUBSCRIPTIONCLIENT", "JWT"]));
    var value_34;
    if (req_2.locals.q) {
      value_34 = {};
      _.map(req_2.locals.q, function (arg1_27, arg2_3) {
        if (["type", "room_id", "active"].indexOf(arg2_3) != -1) {
          value_34[arg2_3] = arg1_27;
        }
      });
    }
    var value_35 = rh.stringToBoolean(req_2.query.DIFFSUB);
    getExperienceCache().then(function () {
      if (req_2.query.SUBSCRIPTIONCLIENT) {
        var items_3 = [];
        var value_36;
        experiencesPassThroughCache.start({
          cacheKey: value_33,
          req: req_2,
          res: res_2,
          setupRouteListeners: function (arg1_28) {
            var callback_2 = function (arg1_29) {
              if (value_34) {
                arg1_29 = rh.loadQ(value_34, [arg1_29]);
                if (arg1_29.length > 0) arg1_29 = arg1_29[0];
              }
              if (fl_2) arg1_29 = rh.filterItem(arg1_29, fl_2);
              if (Object.keys(arg1_29).length > 0) {
                arg1_28({
                  active_state_changed: arg1_29
                });
              }
            };
            value_36 = function (arg1_30, arg2_4) {
              if (req_2.locals.q) {
                arg1_30 = rh.loadQ(req_2.locals.q, arg1_30);
              }
              let value_38 = false;
              if (items_3 && items_3.length == 0) value_38 = true;
              let arg1_30_2 = arg1_30;
              if (req_2.locals.q) arg1_30_2 = rh.loadQ(req_2.locals.q, arg1_30_2);
              if (fl_2 && Array.isArray(fl_2) && fl_2.length > 0) arg1_30_2 = rh.filterItems(arg1_30_2, fl_2, false);
              let value_39 = rh.compareObjects(items_3, arg1_30_2);
              if (arg2_4 || value_38 || !value_35) {
                if (arg2_4 || value_39.length > 0 || items_3.length != 0 && arg1_30_2.length == 0) {
                  arg1_28({
                    experiences: arg1_30_2
                  });
                }
              } else {
                if (value_39.length > 0) {
                  arg1_28({
                    roomExperiencesChanged: value_39
                  });
                }
                if (items_3.length != 0 && arg1_30_2.length == 0) {
                  arg1_28({
                    experiences: arg1_30_2
                  });
                }
              }
              items_3 = _.cloneDeep(arg1_30_2);
            };
            var callback_3 = function () {
              return getExperienceCache().then(function (arg1_31) {
                let value_40 = _.values(arg1_31);
                value_36(value_40);
              });
            };
            var value_37 = _.throttle(function () {
              logger.info("projectChangeCallback");
              items_3 = ["stale"];
              cacheContainer = {};
              callback_3();
            }, 1000, {
              leading: false,
              trailing: true
            });
            exports.on("cacheExperiences", callback_3);
            exports.on("roomExperiencesChanged", callback_3);
            exports.on("activeStateChanged", callback_2);
            director.on("bProjectNew", value_37);
            director.on("bProjectLoaded", value_37);
            var callback_4 = function () {
              if (callback_3) {
                exports.removeListener("cacheExperiences", callback_3);
                exports.removeListener("roomExperiencesChanged", callback_3);
              }
              if (value_37) {
                director.removeListener("bProjectNew", value_37);
                director.removeListener("bProjectLoaded", value_37);
              }
              if (callback_2) {
                exports.removeListener("activeStateChanged", callback_2);
              }
            };
            return callback_4;
          },
          initCallback: function (arg1_32) {
            return getExperienceCache().then(function (arg1_33) {
              let value_41 = _.values(arg1_33);
              if (req_2.locals.q) {
                value_41 = rh.loadQ(req_2.locals.q, value_41);
              }
              let value_41_2 = value_41;
              if (req_2.locals.q) value_41_2 = rh.loadQ(req_2.locals.q, value_41_2);
              if (fl_2 && Array.isArray(fl_2) && fl_2.length > 0) value_41_2 = rh.filterItems(value_41_2, fl_2, false);
              arg1_32({
                experiences: value_41_2
              });
              items_3 = _.cloneDeep(value_41_2);
            });
          }
        });
      } else {
        return getExperienceCache().then(function (arg1_34) {
          let value_42 = _.values(arg1_34);
          if (req_2.locals.q) {
            value_42 = rh.loadQ(req_2.locals.q, value_42);
          }
          if (fl_2 && Array.isArray(fl_2) && fl_2.length > 0) value_42 = rh.filterItems(value_42, fl_2, false);
          res_2.send({
            experiences: value_42
          });
        });
      }
    }).catch(function (error_3) {
      res_2.status(400).send({
        error: error_3.message
      });
    });
  });
  router.get("/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
}
