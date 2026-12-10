// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var http = require("http");
var fs = require("fs");
var sift = require("sift");
var ph = require("./programmingHelper");
var Joi = require("joi");
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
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
function checkMacros(arg1, arg2, arg3) {
  var value = director.Items.projectItems.find({
    control: "control4_agent_macros"
  })[0];
  if (!value) {
    arg2.status(404).send({
      error: "No Macros agent present."
    });
    return;
  }
  if (!arg1.locals) arg1.locals = {};
  arg1.locals.deviceId = value.id;
  arg1.locals.projItem = value;
  arg3();
}
function setupRoutes() {
  exports.getMacros = function (arg1_2) {
    return director.sendDeviceCommandPromise(arg1_2, "GET_MACROS", {}).then(function (arg1_3) {
      var macros_2 = rh.parser.toJson(arg1_3, {
        sanitize: false,
        object: true,
        coerce: true
      }).c4soap.macros;
      if (macros_2 && macros_2.macro) macros_2 = macros_2.macro;
      if (!macros_2) macros_2 = [];
      if (!Array.isArray(macros_2)) macros_2 = [macros_2];
      return macros_2;
    });
  };
  router.get("/events", rh.requireAuth("/director-readonly"), rh.parseQ, checkMacros, ph.getEventsReq);
  router.get("/commands", rh.requireAuth("/director-readonly"), rh.parseQ, checkMacros, ph.getItemCommandsReq);
  router.get("/conditionals", rh.requireAuth("/director-readonly"), rh.parseQ, checkMacros, ph.getConditionalsReq);
  router.post("/commands", rh.requireAuth("/director-readonly"), checkMacros, itemsRoutes.getCommandParameters, itemsRoutes.sendItemCommand);
  router.post("/:macroID([0-9]+)", rh.requireAuth("/director-readonly"), checkMacros, function (req_2, res_2) {
    director.sendDeviceCommandPromise(req_2.locals.deviceId, "EXECUTE_MACRO", {
      id: Number(req_2.params.macroID)
    }).then(function (arg1_4) {
      res_2.send({});
    });
  });
  router.post("/", rh.requireAuth("/director-readonly"), checkMacros, function (req_3, res_3) {
    var value_3 = Joi.validate(req_3.body, Joi.object().keys({
      name: Joi.string().required()
    }));
    if (value_3.error) {
      res_3.status(400).send({
        error: value_3.error.message
      });
      return;
    }
    return director.sendDeviceCommandPromise(req_3.locals.deviceId, "ADD_MACRO", {
      name: req_3.body.name
    }).then(function (arg1_5) {
      var c4soap_2 = rh.parser.toJson(arg1_5, {
        sanitize: false,
        object: true,
        coerce: true
      }).c4soap;
      let value_4 = {
        name: req_3.body.name,
        id: c4soap_2.id
      };
      res_3.send(value_4);
    }).catch(function (error_2) {
      res_3.status(400).send({
        error: error_2.message
      });
    });
  });
  var navigatorCache = require("./navigatorCache.js");
  var value_2 = navigatorCache.passThroughCache({
    cacheName: "macroPassThroughCache"
  });
  router.get("", checkMacros, rh.requireAuth("/director-readonly"), function (req_4, res_4) {
    var SUBSCRIPTIONCLIENT_2 = req_4.query.SUBSCRIPTIONCLIENT;
    var value_5 = req_4.baseUrl + req_4.path + JSON.stringify(_.omit(req_4.query, ["SUBSCRIPTIONCLIENT", "JWT", "Q", "QUERY"])) + JSON.stringify(req_4.locals.q);
    if (SUBSCRIPTIONCLIENT_2) {
      let value_6;
      value_2.start({
        cacheKey: value_5,
        req: req_4,
        res: res_4,
        setupRouteListeners: function (arg1_6) {
          MacroEventListener = function (arg1_7) {
            if (arg1_7.iddevice == req_4.locals.deviceId) {
              exports.getMacros(req_4.locals.deviceId).then(function (arg1_8) {
                arg1_6(arg1_8);
              });
            }
          };
          director.on("OnEventAdded", MacroEventListener);
          director.on("OnEventRemoved", MacroEventListener);
          var callback = function () {
            if (MacroEventListener) {
              director.removeListener("OnEventAdded", MacroEventListener);
              director.removeListener("OnEventRemoved", MacroEventListener);
            }
          };
          return callback;
        },
        initCallback: function (arg1_9) {
          exports.getMacros(req_4.locals.deviceId).then(function (arg1_10) {
            arg1_9(arg1_10);
          });
        }
      });
    } else {
      exports.getMacros(req_4.locals.deviceId).then(function (arg1_11) {
        res_4.send(arg1_11);
      });
    }
  });
  router.get("/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.delete("/:macroID([0-9]+)", checkMacros, rh.requireAuth("/director-readonly"), function (req_5, res_5) {
    exports.getMacros(req_5.locals.deviceId).then(function (arg1_12) {
      let number = Number(req_5.params.macroID);
      let value_7 = _.find(arg1_12, function (arg1_13) {
        return arg1_13.id == number;
      });
      if (!value_7) {
        res_5.status(400).send({
          error: "Unknown macro id"
        });
        return;
      }
      return director.sendDeviceCommandPromise(req_5.locals.deviceId, "DELETE_MACRO", {
        id: number
      }).then(function (arg1_14) {
        res_5.send({});
      });
    });
  });
  router.get("/:macroID([0-9]+)", checkMacros, rh.requireAuth("/director-readonly"), function (req_6, res_6) {
    exports.getMacros(req_6.locals.deviceId).then(function (arg1_15) {
      var value_8 = sift({
        id: Number(req_6.params.macroID)
      }, arg1_15);
      if (value_8.length > 0) res_6.send(value_8); else res_6.status(404).send();
    }).catch(function (error_3) {
      res_6.status(400).send({
        error: "Unable to get macros:" + error_3.message
      });
    });
  });
}
