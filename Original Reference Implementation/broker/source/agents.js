// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var http = require("http");
var fs = require("fs");
var Promise = require("bluebird");
var sift = require("sift");
var dsdc;
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var itemsRoutes = null;
var updateService = null;
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  if (!dsdc) dsdc = Promise.promisify(director.sendDeviceCommand);
  setupRoutes();
  return router;
};
var agent_control_map = {
  control4_agent_adv_lighting: "advanced_lighting",
  control4_agent_audioscenes: "media_scenes",
  control4_agent_custombuttons: "custom_buttons",
  control4_agent_driverupdate: "driver_update",
  control4_agent_emailnotification: "email_notification",
  control4_agent_notification: "push_notification",
  control4_agent_remoteaccess: "remote_access",
  control4_agent_screensaver: "screensaver",
  control4_agent_uiconfiguration: "ui_configuration",
  control4_agent_updatemanager: "update_manager",
  control4_agent_diagnostics: "system_diagnostics",
  control4_agent_timer: "timer_agent",
  control4_agent_videointercom: "communication"
};
var agent_name_map = {
  Color: "color_preset"
};
function checkAgents(arg1, arg2, arg3) {
  if (!arg1.locals) arg1.locals = {};
  arg1.locals.agents = [];
  var value = director.Items.projectItems.find({
    type: 9
  });
  arg1.locals.agents = [];
  _.each(value, function (arg1_2) {
    if (agent_control_map[arg1_2.control]) arg1.locals.agents.push(agent_control_map[arg1_2.control]); else if (arg1_2.control && arg1_2.control != "lua_gen") arg1.locals.agents.push(arg1_2.control.match(/control4_agent_(.+)$/)[1]); else if (agent_name_map[arg1_2.name]) arg1.locals.agents.push(agent_name_map[arg1_2.name]); else arg1.locals.agents.push(arg1_2.name);
  });
  arg3();
}
var implementedAgents = [];
function addImplementedAgent(arg1_3, arg2_2) {
  var value_2 = require(arg1_3);
  router.use("/" + arg2_2, value_2.init());
  implementedAgents.push(arg2_2);
}
function setupRoutes() {
  router.get("", checkAgents, function (req, res) {
    res.send(req.locals.agents);
  });
  addImplementedAgent("./advancedlightingAgent.js", "advanced_lighting");
  addImplementedAgent("./historyAgent.js", "history");
  addImplementedAgent("./customButtonsAgent.js", "custom_buttons");
  addImplementedAgent("./macrosAgent.js", "macros");
  addImplementedAgent("./audioscenesAgent.js", "media_scenes");
  addImplementedAgent("./announcementsAgent.js", "announcements");
  addImplementedAgent("./mediagroupsAgent.js", "media_groups");
  addImplementedAgent("./schedulerAgent.js", "scheduler");
  addImplementedAgent("./backupAgent.js", "backup");
  addImplementedAgent("./pushNotificationAgent.js", "push_notification");
  addImplementedAgent("./emailNotificationAgent.js", "email_notification");
  addImplementedAgent("./identityAgent.js", "identity");
  addImplementedAgent("./uiconfigurationAgent.js", "ui_configuration");
  addImplementedAgent("./colorPresetAgent.js", "color_preset");
  router.get(".*", function (req_2, res_2) {
    res_2.status(501).send({
      status: "Convenience functionality not yet implemented."
    });
  });
}
