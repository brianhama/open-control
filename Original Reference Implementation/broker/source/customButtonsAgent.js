// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var http = require("http");
var fs = require("fs");
var sift = require("sift");
var Promise = require("bluebird");
var ph = require("./programmingHelper");
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var updateService = null;
var itemsRoutes = null;
var dashboardConvenience = null;
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  dashboardConvenience = require("./dashboardConvenience.js");
  setupRoutes();
  return router;
};
function checkCustomButtons(arg1, arg2, arg3) {
  var value = director.Items.projectItems.find({
    control: "control4_agent_custombuttons"
  })[0];
  if (!value) {
    arg2.status(404).send({
      error: "No Custom Buttons agent present."
    });
    return;
  }
  if (!arg1.locals) arg1.locals = {};
  arg1.locals.deviceId = value.id;
  arg1.locals.projItem = value;
  arg3();
}
var cmds = ["PRESS_BUTTON", "RELEASE_BUTTON"];
exports.getButtonList = function (arg1_2) {
  var value_2 = director.Items.projectItems.find({
    control: "control4_agent_custombuttons"
  })[0];
  if (!value_2) {
    return Promise.resolve({});
  }
  return director.sendDeviceCommandPromise(value_2.id, "GET_ALL_SCREENS", {}).then(function (arg1_3) {
    var screens_2 = rh.parser.toJson(arg1_3, {
      sanitize: false,
      object: true,
      coerce: true
    }).c4soap.screens;
    if (screens_2 && screens_2.screen) screens_2 = screens_2.screen;
    if (!screens_2) screens_2 = [];
    if (!Array.isArray(screens_2)) screens_2 = [screens_2];
    for (var value_3 = 0; value_3 < screens_2.length; value_3++) {
      var value_4 = screens_2[value_3];
      value_4.buttons = value_4.buttons.button;
      if (!Array.isArray(value_4.buttons)) {
        if (value_4.buttons) value_4.buttons = [value_4.buttons]; else value_4.buttons = [];
      }
    }
    return Promise.resolve(screens_2);
  });
};
function getCustomButton(arg1_4) {
  return exports.getButtonList().then(function (arg1_5) {
    var value_5;
    for (var value_6 = 0; value_6 < arg1_5.length; value_6++) {
      var value_7 = sift({
        id: Number(arg1_4)
      }, arg1_5[value_6].buttons);
      if (value_7.length > 0) {
        value_5 = value_7[0];
        break;
      }
    }
    return Promise.resolve(value_5);
  });
}
function setupRoutes() {
  dashboardConvenience.registerDashboardTile({
    name: "CustomButtons",
    desc: "Custom Buttons in project",
    params: {},
    handler: exports.getButtonList
  });
  router.get("/events", rh.requireAuth("/director-readonly"), rh.parseQ, checkCustomButtons, ph.getEventsReq);
  router.get("/commands", rh.requireAuth("/director-readonly"), rh.parseQ, checkCustomButtons, ph.getItemCommandsReq);
  router.get("/conditionals", rh.requireAuth("/director-readonly"), rh.parseQ, checkCustomButtons, ph.getConditionalsReq);
  router.post("/commands", rh.requireAuth("/director-readonly"), checkCustomButtons, itemsRoutes.getCommandParameters, itemsRoutes.sendItemCommand);
  router.post("/:customButtonId([0-9]+)/commands", rh.requireAuth("/director-readonly"), checkCustomButtons, itemsRoutes.getCommandParameters, function (req, res) {
    req.locals.tParams = {
      ID: Number(req.params.customButtonId)
    };
    itemsRoutes.sendItemCommand(req, res);
  });
  router.get("/:customButtonId([0-9]+)", checkCustomButtons, rh.requireAuth("/director-readonly"), function (req_2, res_2) {
    getCustomButton(req_2.params.customButtonId).then(function (arg1_6) {
      if (arg1_6) res_2.send(arg1_6); else res_2.status(404).send();
    }).catch(function (error_2) {
      res_2.status(400).send({
        error: "Unable to get custom buttons:" + error_2.message
      });
    });
  });
  router.get("", checkCustomButtons, rh.requireAuth("/director-readonly"), function (req_3, res_3) {
    exports.getButtonList().then(function (arg1_7) {
      res_3.send(arg1_7);
    }).catch(function (error_3) {
      res_3.status(400).send({
        error: "Unable to get custom buttons:" + error_3.message
      });
    });
  });
}
