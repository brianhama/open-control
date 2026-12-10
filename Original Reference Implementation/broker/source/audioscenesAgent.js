// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var http = require("http");
var fs = require("fs");
var sift = require("sift");
var ph = require("./programmingHelper.js");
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
function checkAgentExists(arg1, arg2, arg3) {
  var value = director.Items.projectItems.find({
    control: "control4_agent_audioscenes"
  })[0];
  if (!value) {
    arg2.status(404).send({
      error: "No control4_agent_audioscenes agent present."
    });
    return;
  }
  if (!arg1.locals) arg1.locals = {};
  arg1.locals.deviceId = value.id;
  arg1.locals.projItem = value;
  arg3();
}
function setupRoutes() {
  router.get("", checkAgentExists, rh.requireAuth("/director-readonly"), function (req, res) {
    director.sendDeviceCommand(req.locals.deviceId, "GET_SCENE_LIST", {}, function (arg1_2, arg2_2) {
      var scenes_2 = rh.parser.toJson(arg2_2, {
        sanitize: false,
        object: true,
        coerce: true
      }).c4soap.scenes;
      if (scenes_2 && scenes_2.scene) scenes_2 = scenes_2.scene;
      if (!scenes_2) scenes_2 = [];
      if (!Array.isArray(scenes_2)) scenes_2 = [scenes_2];
      res.send(scenes_2);
    });
  });
  router.get("/commands", checkAgentExists, rh.requireAuth("/director-readonly"), ph.getItemCommandsReq);
  router.get("/events", checkAgentExists, rh.requireAuth("/director-readonly"), ph.getEventsReq);
  router.post("/:id([0-9]+)/command", rh.requireAuth("/director-readonly"), checkAgentExists, itemsRoutes.getCommandParameters, function (req_2, res_2) {
    if (cmds.indexOf(req_2.locals.command) == -1) {
      res_2.status(400).send({
        error: "unsupported command"
      });
    }
    if (isNaN(req_2.params.id)) {
      res_2.status(400).send({
        error: "button id must be a number"
      });
    }
    req_2.locals.tParams.id = Number(req_2.params.id);
    console.log(req_2.locals.tParams);
    req_2.locals.isAsync = true;
    itemsRoutes.sendItemCommand(req_2, res_2);
  });
}
