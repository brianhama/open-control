// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var events = require("events");
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
exports = module.exports = new events.EventEmitter();
exports.statuses = {};
function emitEvent(eventName, payload) {
  setImmediate(function () {
    exports.emit(eventName, payload);
  });
}
exports.updateStatus = function (statusUpdate) {
  logger.info("Broker status:", statusUpdate);
  var value = _.keys(statusUpdate)[0];
  if (statusUpdate[value] != exports.statuses[value]) {
    _.merge(exports.statuses, statusUpdate);
    emitEvent("bStatus", statusUpdate);
  }
};
exports.updateProgress = function (statusName, completed, total) {
  var value_2 = 100 * (completed / total);
  var value_3 = {};
  value_3[statusName] = Math.round(value_2);
  exports.updateStatus(value_3);
};
exports.updateProgressThrottledWorker = _.throttle(exports.updateProgress, 1000, {
  leading: true,
  trailing: false
});
exports.updateProgressThrottled = function (statusName_2, completed_2, total_2) {
  if (!total_2) return;
  if (typeof exports.statuses[statusName_2] == "undefined" || completed_2 == 0) exports.updateProgress(statusName_2, completed_2, total_2); else if (completed_2 / total_2 == 1) exports.updateProgress(statusName_2, completed_2, total_2); else exports.updateProgressThrottledWorker(statusName_2, completed_2, total_2);
};
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  setupRoutes();
  return router;
};
function buildStatus() {
  var value_4 = {
    director: director.DirectorStatus
  };
  _.merge(value_4, exports.statuses);
  return value_4;
}
function setupRoutes() {
  router.get("/", rh.parseQ, function (req, res) {
    var SUBSCRIPTIONCLIENT_2 = req.query.SUBSCRIPTIONCLIENT;
    var fl_2 = req.locals.fl;
    if (SUBSCRIPTIONCLIENT_2) {
      var value_5 = false;
      if (req.query.BUNDLE) value_5 = true;
      var value_6 = null;
      var timestamp = Date.now();
      var items = [];
      var value_7 = _.throttle(function () {
        if (items.length > 0) {
          var items_2 = items;
          items = [];
          value_6.emitToClient(items_2);
        }
      }, 200, {
        leading: true,
        trailing: true
      });
      value_6 = ev.addSubscription({
        route: req.baseUrl + req.path,
        url: req.originalUrl
      });
      var subscriptionId_2 = value_6.initSubscription(req);
      value_6.addEvent("bDirectorStatus");
      value_6.addEvent("bStatus");
      value_6.addEvent({
        OnSystemEvent: "OnControllerDisabled"
      });
      value_6.addEvent({
        OnSystemEvent: "OnNetworkBindingStatusChanged"
      });
      value_6.addEvent({
        OnSystemEvent: "OnVariableChanged"
      });
      var callback = function (arg1) {
        var value_8 = fl_2.length > 0;
        if (value_8) arg1 = _.pick(arg1, fl_2);
        if (Object.keys(arg1).length > 0) {
          if (value_5) {
            items.push(arg1);
            value_7();
          } else {
            value_6.emitToClient(arg1);
          }
        }
      };
      value_6.on("bDirectorStatus", function (arg1_2) {
        callback({
          director: arg1_2
        });
      });
      value_6.on("bStatus", function (arg1_3) {
        callback(arg1_3);
      });
      value_6.on("OnSystemEvent", function (arg1_4) {
        var timestamp_2 = Date.now();
        if (timestamp_2 > timestamp + 5000) {
          if (director.gIsLocked) callback({
            director: "locked"
          }); else callback({
            director: "alive"
          });
          timestamp = timestamp_2;
        }
        if (arg1_4.evtName == "OnControllerDisabled") {
          callback({
            director: "controller_disabled"
          });
        }
      });
      value_6.on("end", function () {});
      value_6.on("start", function () {
        callback(buildStatus());
      });
      value_6.init(SUBSCRIPTIONCLIENT_2);
      res.send({
        subscriptionId: subscriptionId_2
      });
    } else {
      res.send(buildStatus());
    }
  });
  router.get("/html", rh.genericSubscription);
}
