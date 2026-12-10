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
function checkAgent(arg1, arg2, arg3) {
  var value_2 = director.Items.projectItems.find({
    name: "Color"
  })[0];
  if (!value_2) {
    arg2.status(404).send({
      error: "No color preset agent present."
    });
    return;
  }
  if (!arg1.locals) arg1.locals = {};
  arg1.locals.deviceId = value_2.id;
  arg1.locals.projItem = value_2;
  arg3();
}
var Joi = require("joi");
const {reset} = require("./config");
Joi = Joi.extend(arg1_2 => ({
  base: arg1_2.array(),
  name: "stringArray",
  coerce: (arg1_3, arg2_2, arg3_2) => {
    if (typeof arg1_3 === "string") return arg1_3.split ? arg1_3.split(",") : arg1_3; else return arg1_3;
  }
}));
function getPresets(arg1_4) {
  let items_2 = [];
  let value_3 = arg1_4 + ":1001";
  let value_4 = director.VariablesTableIndexed[value_3];
  if (value_4 && value_4.value && value_4.value.presets) items_2 = value_4.value.presets.preset;
  if (!Array.isArray(items_2)) items_2 = [items_2];
  return Promise.resolve(items_2);
}
function getPreset(arg1_5, arg2_3) {
  return getPresets(arg1_5).then(function (arg1_6) {
    let value_5 = sift(arg2_3, arg1_6)[0];
    if (!value_5) {
      return Promise.reject(new Error("preset identified by " + JSON.stringify(arg2_3) + " does not exist"));
    }
    return value_5;
  });
}
function setupRoutes() {
  router.get("", checkAgent, rh.requireAuth("/director-readonly"), function (req, res) {
    req.locals.q = {
      variableId: 1001
    };
    itemsRoutes.itemVariablesReq(req, res, undefined, req.locals.deviceId, function (arg1_7) {
      let value_6 = arg1_7[0];
      if (value_6 && value_6.value && value_6.value.presets.preset) value_6 = value_6.value.presets.preset;
      if (!Array.isArray(value_6)) value_6 = [value_6];
      return value_6;
    });
  });
  router.get("/html", rh.requireAuth("/director-readonly"), rh.parseQ, checkAgent, rh.genericSubscription);
  router.get("/events", rh.requireAuth("/director-readonly"), rh.parseQ, checkAgent, ph.getEventsReq);
  router.get("/commands", rh.requireAuth("/director-readonly"), rh.parseQ, checkAgent, ph.getItemCommandsReq);
  router.get("/conditionals", rh.requireAuth("/director-readonly"), rh.parseQ, checkAgent, ph.getConditionalsReq);
  router.post("/commands", rh.requireAuth("/director-readonly"), checkAgent, itemsRoutes.getCommandParameters, itemsRoutes.sendItemCommand);
  router.get("/variables", checkAgent, rh.parseQ, function (req_2, res_2, next) {
    itemsRoutes.itemVariablesReq(req_2, res_2, undefined, req_2.locals.deviceId);
  });
  function helper(arg1_8, arg2_4, arg3_3) {
    return new Promise(function (resolve_2, reject_2) {
      var value_7 = rh.onWithTimeout(director, "bVariableChanged", function (arg1_9) {
        if (arg1_9.id == arg1_8) {
          if (arg2_4(arg1_9)) {
            value_7({
              clear: true,
              removeListener: true
            });
            resolve_2();
          }
        }
      }, function (arg1_10) {
        value_7({
          clear: true,
          removeListener: true
        });
        reject_2();
      }, arg3_3);
    });
  }
  router.post("", rh.requireAuth("/director-readonly"), checkAgent, function (req_3, res_3) {
    var keys_2 = Joi.object().keys({
      name: Joi.string().required(),
      color_space: Joi.number().valid(0, 1, 2, 3).required(),
      hue: Joi.when("color_space", {
        is: 1,
        then: Joi.number().min(0).max(360).required(),
        otherwise: Joi.forbidden()
      }),
      saturation: Joi.when("color_space", {
        is: 1,
        then: Joi.number().min(0).max(100).required(),
        otherwise: Joi.forbidden()
      }),
      color_x: Joi.when("color_space", {
        is: 0,
        then: Joi.number().min(0).max(100).required(),
        otherwise: Joi.forbidden()
      }),
      color_y: Joi.when("color_space", {
        is: 0,
        then: Joi.number().min(0).max(100).required(),
        otherwise: Joi.forbidden()
      }),
      rgb: Joi.when("color_space", {
        is: 2,
        then: Joi.stringArray().items(Joi.number().integer().min(0).max(255)).single().required(),
        otherwise: Joi.forbidden()
      }),
      color_correlated_temperature: Joi.when("color_space", {
        is: 3,
        then: Joi.number().min(500).max(20000).required(),
        otherwise: Joi.forbidden()
      }),
      category: Joi.any().valid(0, 1).required(),
      read_only: Joi.stringArray().items(Joi.string().valid("0", "1"))
    });
    var value_8 = Joi.validate(req_3.body, keys_2);
    if (value_8.error) {
      res_3.status(400).send({
        error: value_8.error.message
      });
      return;
    }
    let value_9 = {};
    for (let value_10 of Object.keys(req_3.body)) {
      value_9[value_10.toUpperCase()] = req_3.body[value_10];
    }
    let value_11 = helper(req_3.locals.deviceId, arg1_11 => {
      if (arg1_11.variableId == 1001) {
        return true;
      }
      return false;
    }, 10000);
    let value_12 = director.sendDeviceCommandPromise(req_3.locals.deviceId, "ADD_PRESET", value_9).then(function (arg1_12) {
      let response_2 = rh.parser.toJson(arg1_12, {
        sanitize: false,
        object: true,
        coerce: true
      }).c4soap.response;
      if (response_2.status == 0) {
        return Promise.resolve(response_2.id);
      } else {
        throw new Error("ADD_PRESET returned " + response_2.status);
      }
    });
    return Promise.all([value_11, value_12]).then(function (arg1_13) {
      let value_13 = arg1_13[1];
      return getPreset(req_3.locals.deviceId, {
        id: value_13
      }).then(function (arg1_14) {
        res_3.send(arg1_14);
      });
    }).catch(function (error_2) {
      res_3.status(400).send({
        error: error_2.message,
        stack: error_2.stack
      });
    });
  });
  router.put("", rh.requireAuth("/director-readonly"), checkAgent, function (req_4, res_4) {
    var keys_3 = Joi.object().keys({
      name: Joi.string(),
      id: Joi.number().integer(),
      new_name: Joi.string(),
      color_space: Joi.number().valid(0, 1, 2, 3),
      hue: Joi.when("color_space", {
        is: 1,
        then: Joi.number().min(0).max(360).required(),
        otherwise: Joi.forbidden()
      }),
      saturation: Joi.when("color_space", {
        is: 1,
        then: Joi.number().min(0).max(100).required(),
        otherwise: Joi.forbidden()
      }),
      color_x: Joi.when("color_space", {
        is: 0,
        then: Joi.number().min(0).max(100).required(),
        otherwise: Joi.forbidden()
      }),
      color_y: Joi.when("color_space", {
        is: 0,
        then: Joi.number().min(0).max(100).required(),
        otherwise: Joi.forbidden()
      }),
      rgb: Joi.when("color_space", {
        is: 2,
        then: Joi.stringArray().items(Joi.number().integer().min(0).max(255)).single().required()
      }),
      color_correlated_temperature: Joi.when("color_space", {
        is: 3,
        then: Joi.number().min(500).max(20000).required(),
        otherwise: Joi.forbidden()
      }),
      category: Joi.when("name", {
        is: Joi.string(),
        then: Joi.any().valid(0, 1, 2).required(),
        otherwise: Joi.forbidden()
      }),
      read_only: Joi.stringArray().items(Joi.number().valid(0, 1))
    });
    var value_14 = Joi.validate(req_4.body, keys_3);
    if (value_14.error) {
      res_4.status(400).send({
        error: value_14.error.message
      });
      return;
    }
    let value_15 = {
      name: req_4.body.name,
      category: req_4.body.category
    };
    if (req_4.body.id) value_15 = {
      id: req_4.body.id
    };
    let value_16 = {};
    for (let value_17 of Object.keys(req_4.body)) {
      value_16[value_17.toUpperCase()] = req_4.body[value_17];
    }
    getPreset(req_4.locals.deviceId, value_15).then(function (arg1_15) {
      return director.sendDeviceCommandPromise(req_4.locals.deviceId, "EDIT_PRESET", value_16).then(function (arg1_16) {
        let response_3 = rh.parser.toJson(arg1_16, {
          sanitize: false,
          object: true,
          coerce: true
        }).c4soap.response;
        response_3 = response_3.presets.preset;
        res_4.send(response_3);
      });
    }).catch(function (error_3) {
      res_4.status(400).send({
        error: error_3.message,
        stack: error_3.stack
      });
    });
  });
  router.delete("", rh.requireAuth("/director-readonly"), checkAgent, function (req_5, res_5) {
    var keys_4 = Joi.object().keys({
      id: Joi.number().integer(),
      category: Joi.any().valid(0, 1, 2)
    });
    var value_18 = Joi.validate(req_5.body, keys_4);
    if (value_18.error) {
      res_5.status(400).send({
        error: value_18.error.message
      });
      return;
    }
    let value_19 = {};
    for (let value_20 of Object.keys(req_5.body)) {
      value_19[value_20.toUpperCase()] = req_5.body[value_20];
    }
    getPreset(req_5.locals.deviceId, req_5.body).then(function (arg1_17) {
      return director.sendDeviceCommandPromise(req_5.locals.deviceId, "DELETE_PRESET", value_19).then(function (arg1_18) {
        res_5.send({});
      });
    }).catch(function (error_4) {
      res_5.status(400).send({
        error: error_4.message,
        stack: error_4.stack
      });
    });
  });
}
