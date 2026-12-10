// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var http = require("http");
var fs = require("fs");
var sift = require("sift");
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var itemsRoutes = null;
var mediaSessionsConvenience = null;
exports.init = function () {
  ev = require("./eventSubscriptions.js");
  director = require("./director.js");
  sysman = require("./sysman.js");
  logger = require("./logger.js");
  config = require("./config.js");
  itemsRoutes = require("./itemsRoutes.js");
  mediaSessionsConvenience = require("./mediaSessionsConvenience.js");
  setupRoutes();
  return router;
};
function checkAgent(arg1, arg2, arg3) {
  var value = director.Items.projectItems.find({
    control: "control4_agent_media_sessions"
  })[0];
  if (!value) {
    arg2.status(404).send({
      error: "No Media Sessions agent present."
    });
    return;
  }
  if (!arg1.locals) arg1.locals = {};
  arg1.locals.deviceId = value.id;
  arg1.locals.projItem = value;
  arg3();
}
var cmds = ["GET_POSSIBLE_SESSION_GROUPS", "ADD_GROUP_TO_SESSION", "REMOVE_GROUP_FROM_SESSION", "GET_GROUPS", "GET_GROUP", "GROUP_OFF", "REMOVE_ROOMS_FROM_GROUP", "ADD_ROOMS_TO_GROUP", "REPLACE_GROUP_ROOMS", "RENAME_GROUP", "CREATE_GROUP", "DELETE_GROUP", "MODIFY_GROUP", "GET_POSSIBLE_GROUP_ROOMS"];
function setupRoutes() {
  function helper(arg1_2) {
    return director.sendDeviceCommandPromise(arg1_2, "GET_GROUPS", {}).then(function (arg1_3) {
      var groups_2 = rh.parser.toJson(arg1_3, {
        sanitize: false,
        object: true,
        coerce: true
      }).c4soap.groups;
      if (groups_2.group) groups_2 = groups_2.group;
      return Promise.resolve(groups_2);
    });
  }
  function helper_2(arg1_4, arg2_2, arg3_2) {
    if (!arg1_4.locals) arg1_4.locals = {};
    helper(arg1_4.locals.deviceId).then(function (groupsArg) {
      arg1_4.locals.groups = groupsArg;
      arg3_2();
    }).catch(function (error_2) {
      arg3_2();
    });
  }
  function helper_3(arg1_5) {
    if (!Array.isArray(arg1_5)) return [];
    for (var value_2 = 0; value_2 < arg1_5.length; value_2++) {
      var value_3 = arg1_5[value_2];
      if (typeof value_3.rooms == "string") {
        value_3.rooms = value_3.rooms.split(",").map(function (arg1_6) {
          return Number(arg1_6);
        });
      } else value_3.rooms = [Number(value_3.rooms)];
    }
  }
  router.get("", checkAgent, helper_2, rh.parseQ, rh.requireAuth("/director-readonly"), function (req, res) {
    var value_4 = req.locals.fl || [];
    var q_2 = req.locals.q;
    function helper_4(arg1_7) {
      if (q_2) arg1_7 = sift(q_2, arg1_7);
      arg1_7 = _.compact(arg1_7);
      if (value_4 && Array.isArray(value_4) && value_4.length > 0) arg1_7 = rh.filterItems(arg1_7, value_4, false);
      return arg1_7;
    }
    var groups_3 = req.locals.groups;
    helper_3(groups_3);
    groups_3 = helper_4(groups_3);
    res.send(groups_3);
  });
  router.post("/:groupId([0-9]+)/sessions/:sessionId([0-9]+)", checkAgent, helper_2, rh.parseQ, rh.requireAuth("/director-readonly"), function (req_2, res_2) {
    if (Array.isArray(req_2.locals.groups)) {
      var value_5 = false;
      for (var value_6 = 0; value_6 < req_2.locals.groups.length; value_6++) {
        var value_7 = req_2.locals.groups[value_6];
        if (value_7.group_id == Number(req_2.params.groupId)) value_5 = true;
      }
      if (value_5 == false) return res_2.status(400).send({
        error: "Group unknown"
      });
    }
    mediaSessionsConvenience.getSessions(req_2.params.sessionId).then(function (arg1_8) {
      return director.sendDeviceCommandPromise(req_2.locals.deviceId, "ADD_GROUP_TO_SESSION", {
        group_id: req_2.params.groupId,
        session_id: req_2.params.sessionId,
        force: rh.stringToBoolean(req_2.query.FORCE)
      }).then(function (arg1_9) {
        var results_2 = rh.parser.toJson(arg1_9, {
          sanitize: false,
          object: true,
          coerce: true
        }).c4soap.results;
        return res_2.send(results_2);
      });
    }).catch(function (error_3) {
      return res_2.status(400).send({
        error: "Error adding group to session: " + error_3.message
      });
    });
  });
  router.get("/session_groups/:sessionId", checkAgent, helper_2, rh.parseQ, rh.requireAuth("/director-readonly"), function (req_3, res_3) {
    var value_8 = req_3.locals.fl || [];
    var q_3 = req_3.locals.q;
    mediaSessionsConvenience.getSessions(req_3.params.sessionId).then(function (arg1_10) {
      var value_9 = null;
      for (var value_10 = 0; value_10 < arg1_10.length; value_10++) {
        if (arg1_10[value_10].sessionid == req_3.params.sessionId) value_9 = arg1_10[value_10];
      }
      if (!value_9) {
        return res_3.status(400).send({
          error: "session id not found"
        });
      }
      return director.sendDeviceCommandPromise(req_3.locals.deviceId, "GET_POSSIBLE_SESSION_GROUPS", {
        session_id: req_3.params.sessionId
      }).then(function (arg1_11) {
        function helper_5(arg1_12) {
          if (q_3) arg1_12 = sift(q_3, arg1_12);
          arg1_12 = _.compact(arg1_12);
          if (value_8 && Array.isArray(value_8) && value_8.length > 0) arg1_12 = rh.filterItems(arg1_12, value_8, false);
          return arg1_12;
        }
        var groups_4 = rh.parser.toJson(arg1_11, {
          sanitize: false,
          object: true,
          coerce: true
        }).c4soap.groups;
        if (groups_4.group) groups_4 = groups_4.group;
        if (!Array.isArray(groups_4)) groups_4 = [groups_4];
        groups_4 = helper_5(groups_4);
        res_3.send(groups_4);
      });
    });
  });
  router.get("/datatoui", rh.parseQ, checkAgent, rh.requireAuth("/director-readonly"), function (req_4, res_4) {
    req_4.locals.id = req_4.locals.deviceId;
    itemsRoutes.itemDataToUI(req_4, res_4);
  });
  router.get("/datatoui/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
}
