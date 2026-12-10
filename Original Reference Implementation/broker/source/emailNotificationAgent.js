// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var http = require("http");
var fs = require("fs");
var sift = require("sift");
var Promise = require("bluebird");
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
function enhanceTemplate(arg1) {
  arg1.templateId = arg1.templateid;
  delete arg1.templateid;
}
function enhanceTemplates(arg1_2) {
  return Promise.each(arg1_2, function (arg1_3) {
    return enhanceTemplate(arg1_3);
  });
}
function checkAgent(arg1_4, arg2, arg3) {
  var value = director.Items.projectItems.find({
    control: "control4_agent_emailnotification"
  })[0];
  if (!value) {
    arg2.status(404).send({
      error: "No email notification agent present."
    });
    return;
  }
  if (!arg1_4.locals) arg1_4.locals = {};
  arg1_4.locals.deviceId = value.id;
  arg1_4.locals.projItem = value;
  arg3();
}
function setupRoutes() {
  itemsRoutes.addEventManagerRoutes(router, checkAgent, "");
  function helper(arg1_5) {
    return director.sendDeviceCommandPromise(arg1_5, "GET_TEMPLATE_LIST", {}).then(function (arg1_6) {
      var value_2 = rh.parser.toJson(arg1_6, {
        sanitize: false,
        object: true,
        coerce: true
      });
      value_2 = rh.getDerefValue("c4soap.templates.template", value_2, true);
      return value_2;
    });
  }
  router.get("", checkAgent, rh.requireAuth("/director-readonly"), rh.parseQ, function (req, res) {
    var q_2 = req.locals.q;
    var fl_2 = req.locals.fl;
    helper(req.locals.deviceId).then(enhanceTemplates).then(function (arg1_7) {
      if (q_2) arg1_7 = sift(q_2, arg1_7);
      arg1_7 = _.compact(arg1_7);
      if (fl_2 && Array.isArray(fl_2) && fl_2.length > 0) arg1_7 = rh.filterItems(arg1_7, fl_2);
      res.send(arg1_7);
    });
  });
  router.get("/:id([0-9]+)", checkAgent, rh.requireAuth("/director-readonly"), rh.parseQ, function (req_2, res_2) {
    var q_3 = req_2.locals.q;
    var fl_3 = req_2.locals.fl;
    var number = Number(req_2.params.id);
    helper(req_2.locals.deviceId).then(enhanceTemplates).then(function (arg1_8) {
      q_3 = rh.combineQand({
        templateId: number
      }, q_3);
      if (typeof arg1_8 == "undefined") return res_2.status(404).end();
      if (q_3) arg1_8 = sift(q_3, arg1_8);
      if (fl_3 && Array.isArray(fl_3) && fl_3.length > 0) arg1_8 = rh.filterItem(arg1_8, fl_3);
      res_2.send(arg1_8);
    });
  });
}
