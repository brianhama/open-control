// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var ph = require("./programmingHelper");
var http = require("http");
var fs = require("fs");
var sift = require("sift");
var queueAndThrottle = require("./queueAndThrottle.js");
var Joi = require("joi");
var Promise = require("bluebird");
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var updateService = null;
var itemsRoutes = null;
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  setupRoutes();
  return router;
};
function checkAdvancedLighting(arg1, arg2, arg3) {
  var value_2 = director.Items.projectItems.find({
    control: "control4_agent_adv_lighting"
  })[0];
  if (!value_2) {
    arg2.status(404).send({
      error: "No advanced lighting agent present."
    });
    return;
  }
  if (!arg1.locals) arg1.locals = {};
  arg1.locals.deviceId = value_2.id;
  arg1.locals.projItem = value_2;
  arg3();
}
var cmds = ["ACTIVATE_SCENE", "DEACTIVATE_SCENE", "RAMP_SCENE_UP", "RAMP_SCENE_DOWN", "STOP_RAMP_SCENE", "PULSE_SCENE_UP", "PULSE_SCENE_DOWN"];
var dontCoerceTags = ["top_active_color", "top_inactive_color", "btm_active_color", "btm_inactive_color", "toggle_active_color", "toggle_inactive_color"];
function getScenes(arg1_2) {
  return director.sendDeviceCommandPromise(arg1_2, "GET_SCENE_LIST", {}).then(function (arg1_3) {
    var scene_list_2 = rh.parser.toJson(arg1_3, {
      sanitize: false,
      object: true,
      coerce: true
    }).c4soap.scene_list;
    if (scene_list_2 && scene_list_2.scene_info) scene_list_2 = scene_list_2.scene_info;
    if (!scene_list_2) scene_list_2 = [];
    if (!Array.isArray(scene_list_2)) scene_list_2 = [scene_list_2];
    return scene_list_2;
  });
}
var getScene;
exports.getScene = getScene = function (arg1_4, arg2_2) {
  return director.sendDeviceCommandPromise(arg1_4, "GET_SCENE", {
    SCENE_ID: arg2_2
  }).then(function (arg1_5) {
    var AdvScene_2 = rh.parser.toJson(arg1_5, {
      sanitize: false,
      object: true,
      coerce: true,
      coerceexcepttags: dontCoerceTags
    }).c4soap.AdvScene;
    if (!AdvScene_2) AdvScene_2 = {};
    if (AdvScene_2.all_members && AdvScene_2.all_members.AdvSceneMember) {
      if (!Array.isArray(AdvScene_2.all_members.AdvSceneMember)) AdvScene_2.all_members.AdvSceneMember = [AdvScene_2.all_members.AdvSceneMember];
      var AdvSceneMember_2 = AdvScene_2.all_members.AdvSceneMember;
      for (var value_3 = 0; value_3 < AdvSceneMember_2.length; value_3++) {
        if (AdvSceneMember_2[value_3].all_elements && AdvSceneMember_2[value_3].all_elements.element && !Array.isArray(AdvSceneMember_2[value_3].all_elements.element)) {
          AdvSceneMember_2[value_3].all_elements.element = [AdvSceneMember_2[value_3].all_elements.element];
        }
      }
    }
    return AdvScene_2;
  });
};
var updateScenesThrottled = queueAndThrottle.cacheWithArgs({
  cachedFunction: getScenes,
  cacheTimeout: 5000,
  cacheName: "updateScenesCache"
});
exports.getSceneName = function (arg1_6, arg2_3) {
  return updateScenesThrottled.enqueue(arg1_6).then(function (arg1_7) {
    var value_4 = sift({
      scene_id: arg2_3
    }, arg1_7)[0];
    if (value_4) return value_4.name; else return "";
  });
};
function setupRoutes() {
  router.get("", checkAdvancedLighting, rh.requireAuth("/director-readonly"), function (req, res) {
    var value_5 = null;
    var SUBSCRIPTIONCLIENT_2 = req.query.SUBSCRIPTIONCLIENT;
    if (SUBSCRIPTIONCLIENT_2) {
      var items_2 = [];
      value_5 = ev.addSubscription({
        route: req.path,
        url: req.originalUrl
      });
      var subscriptionId_2 = value_5.initSubscription(req);
      value_5.addEvent({
        kind: "OnDataToUI",
        id: Number(req.locals.deviceId)
      });
      value_5.on("OnDataToUI", function (arg1_8) {
        if (arg1_8.data) {
          if (arg1_8.data.hasOwnProperty("adv_scene_added") || arg1_8.data.hasOwnProperty("adv_scene_modified") || arg1_8.data.hasOwnProperty("adv_scene_delete")) {
            getScenes(req.locals.deviceId).then(function (arg1_9) {
              value_5.emitToClient(arg1_9);
            });
          }
        }
      });
      value_5.on("end", function () {});
      value_5.on("start", function () {
        getScenes(req.locals.deviceId).then(function (arg1_10) {
          value_5.emitToClient(arg1_10);
        });
      });
      value_5.init(SUBSCRIPTIONCLIENT_2);
      res.send({
        subscriptionId: subscriptionId_2
      });
    } else {
      getScenes(req.locals.deviceId).then(function (arg1_11) {
        res.send(arg1_11);
      });
    }
  });
  router.get("/html", rh.requireAuth("/director-readonly"), rh.parseQ, checkAdvancedLighting, rh.genericSubscription);
  router.get("/:sceneId([0-9]+)", checkAdvancedLighting, rh.requireAuth("/director-readonly"), function (req_2, res_2) {
    var value_6 = null;
    var SUBSCRIPTIONCLIENT_3 = req_2.query.SUBSCRIPTIONCLIENT;
    if (SUBSCRIPTIONCLIENT_3) {
      var items_3 = [];
      value_6 = ev.addSubscription({
        route: req_2.path,
        url: req_2.originalUrl
      });
      var value_7 = value_6.subscriptionId(req_2);
      value_6.addEvent({
        kind: "OnDataToUI",
        id: Number(req_2.locals.deviceId)
      });
      value_6.on("OnDataToUI", function (arg1_12) {
        if (arg1_12.data) {
          var value_8;
          if (arg1_12.data.hasOwnProperty("adv_scene_added")) value_8 = arg1_12.data.adv_scene_added;
          if (arg1_12.data.hasOwnProperty("adv_scene_modified")) value_8 = arg1_12.data.adv_scene_modified;
          if (arg1_12.data.hasOwnProperty("adv_scene_delete")) value_8 = arg1_12.data.adv_scene_delete;
          if (value_8 !== undefined) {
            getScene(req_2.locals.deviceId, value_8).then(function (arg1_13) {
              value_6.emitToClient(arg1_13);
            });
          }
        }
      });
      value_6.on("end", function () {});
      value_6.on("start", function () {
        getScene(req_2.locals.deviceId, req_2.params.sceneId).then(function (arg1_14) {
          value_6.emitToClient(arg1_14);
        });
      });
      value_6.init(SUBSCRIPTIONCLIENT_3);
      res_2.send({
        subscriptionId: value_7
      });
    } else {
      getScene(req_2.locals.deviceId, req_2.params.sceneId).then(function (arg1_15) {
        res_2.send(arg1_15);
      });
    }
  });
  router.get("/:sceneId([0-9]+)/html", rh.requireAuth("/director-readonly"), rh.parseQ, checkAdvancedLighting, rh.genericSubscription);
  router.get("/events", rh.requireAuth("/director-readonly"), rh.parseQ, checkAdvancedLighting, ph.getEventsReq);
  router.get("/commands", rh.requireAuth("/director-readonly"), rh.parseQ, checkAdvancedLighting, ph.getItemCommandsReq);
  router.get("/conditionals", rh.requireAuth("/director-readonly"), rh.parseQ, checkAdvancedLighting, ph.getConditionalsReq);
  router.post("/commands", rh.requireAuth("/director-readonly"), checkAdvancedLighting, itemsRoutes.getCommandParameters, itemsRoutes.sendItemCommand);
  router.get("/variables", checkAdvancedLighting, rh.parseQ, function (req_3, res_3, next) {
    itemsRoutes.itemVariablesReq(req_3, res_3, undefined, req_3.locals.deviceId);
  });
  router.post("/:sceneId([0-9]+)/commands", rh.requireAuth("/director-readonly"), checkAdvancedLighting, itemsRoutes.getCommandParameters, function (req_4, res_4) {
    if (cmds.indexOf(req_4.locals.command) == -1) {
      res_4.status(400).send({
        error: "unsupported command"
      });
      return;
    }
    getScene(req_4.locals.deviceId, req_4.params.sceneId).then(function (arg1_16) {
      if (arg1_16.scene_id == Number(req_4.params.sceneId)) {
        req_4.locals.tParams = {
          SCENE_ID: req_4.params.sceneId
        };
        itemsRoutes.sendItemCommand(req_4, res_4);
      } else res_4.status(404).send({
        error: "Scene id not found"
      });
    });
  });
  router.post("", rh.requireAuth("/director"), checkAdvancedLighting, function (req_5, res_5) {
    var keys_2 = Joi.object().keys({
      name: Joi.string().min(1).max(25).required()
    });
    var value_9 = Joi.validate(req_5.body, keys_2);
    if (value_9.error) {
      res_5.status(400).send({
        error: value_9.error.message
      });
      return;
    }
    return director.sendDeviceCommandPromise(req_5.locals.deviceId, "NEW_SCENE", {
      name: req_5.body.name
    }).then(function (arg1_17) {
      var AdvScene_3 = rh.parser.toJson(arg1_17, {
        sanitize: false,
        object: true,
        coerce: true,
        coerceexcepttags: dontCoerceTags
      }).c4soap.AdvScene;
      if (!AdvScene_3) {
        res_5.status(400).send({
          error: "Unable to create scene."
        });
        return;
      }
      if (AdvScene_3.all_members == "") AdvScene_3.all_members = [];
      res_5.send(AdvScene_3);
    });
  });
  router.post("/:sceneId([0-9]+)", rh.requireAuth("/director"), checkAdvancedLighting, function (req_6, res_6) {
    var keys_3 = Joi.object().keys({
      CREATE_TOGGLE_SCENE: Joi.any(),
      ADD_MEMBERS: Joi.array().items(Joi.number()),
      RENAME: Joi.string(),
      TRACK_MODE: Joi.number().min(0).max(1),
      HOLD_RATE_UP: Joi.number().min(0).max(100000).multiple(1000),
      HOLD_RATE_DOWN: Joi.number().min(0).max(100000).multiple(1000),
      TOGGLE_ID: Joi.number(),
      BUTTON_ID: Joi.number(),
      ACTIVE_COLOR: Joi.when("BUTTON_ID", {
        is: Joi.number().min(0).max(2).required(),
        then: Joi.string().hex().length(6),
        otherwise: Joi.any().forbidden()
      }),
      INACTIVE_COLOR: Joi.when("BUTTON_ID", {
        is: Joi.number().min(0).max(2).required(),
        then: Joi.string().hex().length(6),
        otherwise: Joi.any().forbidden()
      }),
      USE_CURRENT_LEVELS: Joi.any(),
      USE_CURRENT_COLORS: Joi.any()
    });
    var value_10 = Joi.validate(req_6.body, keys_3);
    if (value_10.error) {
      res_6.status(400).send({
        error: value_10.error.message
      });
      return;
    }
    var body_2 = req_6.body;
    var items_4 = [];
    if (body_2.hasOwnProperty("ADD_MEMBERS")) {
      let callback_2 = function (idsArg) {
        this.message = "Failed to add Members";
        this.ids = idsArg;
        this.name = "FailedMemberError";
      };
      util.inherits(callback_2, Error);
      var callback = function (arg1_18) {
        var value_11 = "";
        for (let value_12 of arg1_18) {
          value_11 += "<MEMBER_ID>" + value_12 + "</MEMBER_ID>";
        }
        value_11 += "";
        return director.sendDeviceCommandPromise(req_6.locals.deviceId, "ADD_MEMBERS", {
          SCENE_ID: req_6.params.sceneId,
          members: {
            type: "xml",
            value: value_11
          }
        }).then(function (arg1_19) {
          var c4soap_2 = rh.parser.toJson(arg1_19, {
            sanitize: false,
            object: true,
            coerce: true
          }).c4soap;
          if (c4soap_2.added_members.failure != "") {
            return Promise.reject(new callback_2(c4soap_2.added_members.failure));
          }
          var MEMBER_ID_2 = c4soap_2.added_members.success.MEMBER_ID;
          if (!Array.isArray(MEMBER_ID_2)) MEMBER_ID_2 = [MEMBER_ID_2];
          return {
            ADD_MEMBERS: MEMBER_ID_2
          };
        }).catch(callback_2, function (error_2) {
          var MEMBER_ID_3 = error_2.ids.MEMBER_ID;
          if (!Array.isArray(MEMBER_ID_3)) MEMBER_ID_3 = [MEMBER_ID_3];
          var items_5 = [];
          for (var value_13 = 0; value_13 < MEMBER_ID_3.length; value_13++) {
            var value_14 = director.ItemTableIndexedByDevice[MEMBER_ID_3[value_13]];
            if (MEMBER_ID_3[value_13] != value_14.protocolId) items_5.push(value_14.protocolId);
          }
          if (items_5.length > 0) {
            return callback(items_5);
          } else {
            return Promise.reject(new Error("Unable to add members to scene: ", JSON.stringify(MEMBER_ID_3)));
          }
        });
      };
      items_4.push(callback(body_2.ADD_MEMBERS));
      delete body_2.ADD_MEMBERS;
    }
    if (body_2.hasOwnProperty("CREATE_TOGGLE_SCENE")) {
      items_4.push(director.sendDeviceCommandPromise(req_6.locals.deviceId, "CREATE_TOGGLE_SCENE", {
        SCENE_ID: req_6.params.sceneId
      }).then(function (arg1_20) {
        var c4soap_3 = rh.parser.toJson(arg1_20, {
          sanitize: false,
          object: true,
          coerce: true
        }).c4soap;
        if (!c4soap_3.hasOwnProperty("success")) {
          throw new Error(c4soap_3.failure);
        }
        return {
          CREATE_TOGGLE_SCENE: c4soap_3
        };
      }));
      delete body_2.CREATE_TOGGLE_SCENE;
    }
    if (Object.keys(body_2).length > 0) {
      body_2.SCENE_ID = req_6.params.sceneId;
      items_4.push(director.sendDeviceCommandPromise(req_6.locals.deviceId, "EDIT_SCENE", body_2).then(function (arg1_21) {
        var c4soap_4 = rh.parser.toJson(arg1_21, {
          sanitize: false,
          object: true,
          coerce: true
        }).c4soap;
        var value_15 = {};
        value_15.EDIT_SCENE = c4soap_4;
        return value_15;
      }));
    }
    Promise.all(items_4).then(function (arg1_22) {
      return getScene(req_6.locals.deviceId, req_6.params.sceneId).then(function (arg1_23) {
        res_6.send(arg1_23);
      });
    }).catch(function (error_3) {
      res_6.status(400).send({
        error: error_3.message,
        stack: error_3.stack
      });
    });
  });
  router.post("/:sceneId([0-9]+)/:memberId([0-9]+)", rh.requireAuth("/director"), checkAdvancedLighting, function (req_7, res_7) {
    var optionalQueryParam = rh.getOptionalQueryParam(req_7.query.RETURNSCENE, true);
    req_7.body = _.mapKeys(req_7.body, function (arg1_24, arg2_4) {
      return arg2_4.toLowerCase();
    });
    var value_16 = Joi.object().keys({
      track_level_tracking: Joi.number().integer().min(0).max(4),
      track_level: Joi.number().integer().min(0).max(100),
      track_color_tracking: Joi.number().integer().min(0).max(2),
      track_color_x: Joi.number().min(0).max(100),
      track_color_y: Joi.number().min(0).max(100),
      flash: Joi.boolean(),
      ignore_ramp: Joi.boolean(),
      add_element: Joi.boolean()
    }).rename("track_lvl", "track_level", {
      ignoreUndefined: true
    }).rename("track_mode", "track_level_tracking", {
      ignoreUndefined: true
    }).and("track_color_x", "track_color_y");
    var value_17 = Joi.validate(req_7.body, value_16);
    if (value_17.error) {
      res_7.status(400).send({
        error: value_17.error.message
      });
      return;
    }
    var value_18 = value_17.value;
    var items_6 = [];
    var keys_4 = Object.keys(value_18);
    if (value_18.hasOwnProperty("add_element")) {
      var value_19 = {};
      value_19.SCENE_ID = req_7.params.sceneId;
      value_19.MEMBER_ID = req_7.params.memberId;
      items_6.push(director.sendDeviceCommandPromise(req_7.locals.deviceId, "ADD_ELEMENT", value_19).then(function (arg1_25) {
        var c4soap_5 = rh.parser.toJson(arg1_25, {
          sanitize: false,
          object: true,
          coerce: true
        }).c4soap;
        var value_20 = {};
        value_20.add_element = c4soap_5.element;
        return value_20;
      }));
      delete value_18.add_element;
      keys_4 = Object.keys(value_18);
    }
    if (keys_4.length > 0) {
      value_18.SCENE_ID = req_7.params.sceneId;
      value_18.MEMBER_ID = req_7.params.memberId;
      items_6.push(director.sendDeviceCommandPromise(req_7.locals.deviceId, "EDIT_MEMBER", value_18).then(function (arg1_26) {
        var c4soap_6 = rh.parser.toJson(arg1_26, {
          sanitize: false,
          object: true,
          coerce: true
        }).c4soap;
        var value_21 = {};
        if (!c4soap_6.hasOwnProperty("success")) {
          throw new Error(c4soap_6.failure);
        }
        value_21.EDIT_MEMBER = c4soap_6;
        return value_21;
      }));
    }
    Promise.all(items_6).then(function (arg1_27) {
      if (optionalQueryParam) return getScene(req_7.locals.deviceId, req_7.params.sceneId).then(function (arg1_28) {
        res_7.send(arg1_28);
      }); else res_7.send({});
    }).catch(function (error_4) {
      res_7.status(400).send({
        error: error_4.message,
        stack: error_4.stack
      });
    });
  });
  router.post("/:sceneId([0-9]+)/:memberId([0-9]+)/:elementId([0-9]+)", rh.requireAuth("/director"), checkAdvancedLighting, function (req_8, res_8) {
    var optionalQueryParam_2 = rh.getOptionalQueryParam(req_8.query.RETURNSCENE, true);
    req_8.body = _.mapKeys(req_8.body, function (arg1_29, arg2_5) {
      return arg2_5.toLowerCase();
    });
    var value_22 = Joi.object().keys({
      delay: Joi.number().integer().min(0),
      level_rate: Joi.number().integer().min(0),
      level: Joi.number().integer().min(0).max(100),
      use_current_level: Joi.boolean(),
      level_enabled: Joi.boolean(),
      color_enabled: Joi.boolean(),
      color_mode: Joi.number().integer().min(0).max(1),
      color_x: Joi.number().min(0).max(100),
      color_y: Joi.number().min(0).max(100),
      color_correlated_temperature: Joi.number().min(500).max(20000),
      color_preset_id: Joi.number().integer(),
      color_preset_origin: Joi.number().integer(),
      color_rate: Joi.number().integer(),
      use_current_color: Joi.boolean(),
      level_preset_id: Joi.number().integer()
    }).rename("levelenabled", "level_enabled", {
      ignoreUndefined: true
    }).rename("levelrate", "level_rate", {
      ignoreUndefined: true,
      multiple: true
    }).rename("rate", "level_rate", {
      ignoreUndefined: true,
      multiple: true
    }).rename("colorenabled", "color_enabled", {
      ignoreUndefined: true
    }).rename("colormode", "color_mode", {
      ignoreUndefined: true
    }).rename("colorx", "color_x", {
      ignoreUndefined: true
    }).rename("colory", "color_y", {
      ignoreUndefined: true
    }).rename("colorcorrelatedtemperature", "color_correlated_temperature", {
      ignoreUndefined: true
    }).rename("colorpresetid", "color_preset_id", {
      ignoreUndefined: true
    }).rename("colorpresetorigin", "color_preset_origin", {
      ignoreUndefined: true
    }).rename("colorrate", "color_rate", {
      ignoreUndefined: true
    }).rename("usecurrentcolor", "use_current_color", {
      ignoreUndefined: true
    }).rename("usecurrentlevel", "use_current_level", {
      ignoreUndefined: true
    }).rename("levelpresetid", "level_preset_id", {
      ignoreUndefined: true
    }).and("color_preset_id", "color_preset_origin");
    var value_23 = Joi.validate(req_8.body, value_22);
    if (value_23.error) {
      res_8.status(400).send({
        error: value_23.error.message
      });
      return;
    }
    var items_7 = [];
    var keys_5 = Object.keys(value_23.value);
    var value_24 = value_23.value;
    if (keys_5.length > 0) {
      value_24.SCENE_ID = req_8.params.sceneId;
      value_24.MEMBER_ID = req_8.params.memberId;
      value_24.ELEMENT_ID = req_8.params.elementId;
      items_7.push(director.sendDeviceCommandPromise(req_8.locals.deviceId, "EDIT_ELEMENT", value_24).then(function (arg1_30) {
        var c4soap_7 = rh.parser.toJson(arg1_30, {
          sanitize: false,
          object: true,
          coerce: true
        }).c4soap;
        var value_25 = {};
        if (!c4soap_7.hasOwnProperty("success")) {
          throw new Error(c4soap_7.failure);
        }
        value_25.EDIT_MEMBER = c4soap_7;
        return value_25;
      }));
    }
    Promise.all(items_7).then(function (arg1_31) {
      if (optionalQueryParam_2) {
        return getScene(req_8.locals.deviceId, req_8.params.sceneId).then(function (arg1_32) {
          res_8.send(arg1_32);
        });
      } else {
        res_8.send({});
      }
    }).catch(function (error_5) {
      res_8.status(400).send({
        error: error_5.message,
        stack: error_5.stack
      });
    });
  });
  router.delete("/:sceneId([0-9]+)", rh.requireAuth("/director"), checkAdvancedLighting, function (req_9, res_9) {
    var sceneId_2 = req_9.params.sceneId;
    if (!sceneId_2) {
      res_9.status(400).send({
        error: "Must specify a scene id"
      });
      return;
    }
    var value_26 = director.onDataToUIWithTimeout(req_9.locals.deviceId, function (arg1_33) {
      var adv_scene_delete_2 = arg1_33.data.adv_scene_delete;
      if (typeof adv_scene_delete_2 !== undefined && adv_scene_delete_2 == sceneId_2) {
        logger.info("Deleted adv light scene " + sceneId_2);
        res_9.send({});
        value_26({
          clear: true,
          removeListener: true
        });
      }
    }, function (arg1_34) {
      res_9.status(400).send({
        error: arg1_34.message
      });
    }, 10000);
    return director.sendDeviceCommandPromise(req_9.locals.deviceId, "DELETE_SCENE", {
      SCENE_ID: sceneId_2
    }).then(function (arg1_35) {
      var c4soap_8 = rh.parser.toJson(arg1_35, {
        sanitize: false,
        object: true,
        coerce: true
      }).c4soap;
      if (!c4soap_8.hasOwnProperty("success")) {
        res_9.status(400).send({
          error: arg1_35
        });
      }
    });
  });
  router.delete("/:sceneId([0-9]+)/:memberId([0-9]+)", rh.requireAuth("/director"), checkAdvancedLighting, function (req_10, res_10) {
    var sceneId_3 = req_10.params.sceneId;
    if (!sceneId_3) {
      res_10.status(400).send({
        error: "Must specify a scene id"
      });
      return;
    }
    var memberId_2 = req_10.params.memberId;
    if (!memberId_2) {
      res_10.status(400).send({
        error: "Must specify a device id"
      });
      return;
    }
    return director.sendDeviceCommandPromise(req_10.locals.deviceId, "DELETE_MEMBER", {
      SCENE_ID: sceneId_3,
      MEMBER_ID: memberId_2
    }).then(function (arg1_36) {
      var c4soap_9 = rh.parser.toJson(arg1_36, {
        sanitize: false,
        object: true,
        coerce: true
      }).c4soap;
      if (!c4soap_9.hasOwnProperty("success")) {
        res_10.status(400).send({
          error: arg1_36
        });
        return;
      }
      return getScene(req_10.locals.deviceId, req_10.params.sceneId).then(function (arg1_37) {
        res_10.send(arg1_37);
      });
    });
  });
  router.delete("/:sceneId([0-9]+)/:memberId([0-9]+)/:elementId([0-9]+)", rh.requireAuth("/director"), checkAdvancedLighting, function (req_11, res_11) {
    var sceneId_4 = req_11.params.sceneId;
    if (!sceneId_4) {
      res_11.status(400).send({
        error: "Must specify a scene id"
      });
      return;
    }
    var memberId_3 = req_11.params.memberId;
    if (!memberId_3) {
      res_11.status(400).send({
        error: "Must specify a member id"
      });
      return;
    }
    var elementId_2 = req_11.params.elementId;
    if (!elementId_2) {
      res_11.status(400).send({
        error: "Must specify a element id"
      });
      return;
    }
    return director.sendDeviceCommandPromise(req_11.locals.deviceId, "DELETE_ELEMENT", {
      SCENE_ID: sceneId_4,
      MEMBER_ID: memberId_3,
      ELEMENT_ID: elementId_2
    }).then(function (arg1_38) {
      var c4soap_10 = rh.parser.toJson(arg1_38, {
        sanitize: false,
        object: true,
        coerce: true
      }).c4soap;
      if (!c4soap_10.hasOwnProperty("success")) {
        res_11.status(400).send({
          error: arg1_38
        });
        return;
      }
      return getScene(req_11.locals.deviceId, req_11.params.sceneId).then(function (arg1_39) {
        res_11.send(arg1_39);
      });
    });
  });
}
