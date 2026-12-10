// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var _ = require("lodash");
var Promise = require("bluebird");
var router = require("express").Router();
var events = require("events");
var mdns;
var director = null;
var logger = null;
var config = null;
var ip;
exports = module.exports = new events.EventEmitter();
exports.onList = [];
exports.onceList = [];
function directorOn() {
  var value = Array.prototype.slice.call(arguments);
  exports.onList.push({
    key: value[0],
    val: value[1]
  });
  director.on.apply(director, value);
}
function directorOnce() {
  var value_2 = Array.prototype.slice.call(arguments);
  exports.onceList.push({
    key: value_2[0],
    val: value_2[1]
  });
  director.once.apply(director, value_2);
}
exports.destroy = function () {
  console.log("Removing all listeners.");
  mdns.removeAllListeners();
  mdns = null;
  _.each(exports.onList, function (arg1, arg2) {
    console.log("removelistener on: ", arg1.key);
    director.removeListener(arg1.key, arg1.val);
  });
  _.each(exports.onceList, function (arg1_2, arg2_2) {
    console.log("removelistener on: ", arg1_2.key);
    director.removeListener(arg1_2.key, arg1_2.val);
  });
};
exports.init = function () {
  director = require("./director");
  logger = require("./logger");
  config = require("./config");
  exports.isDiscoverable = false;
  exports.discoveryDeviceId = null;
  ip = config.get("localIP");
  setupRoutes();
  return router;
};
function setupRoutes() {
  var value_3 = require("bonjour")();
  var value_4 = (director.directorMAC || "virtual").toLowerCase();
  var value_5 = {
    mac: director.directorMAC,
    projectName: director.ProjectName
  };
  var value_6 = value_3.publish({
    name: "Control4",
    type: "http",
    port: 80,
    host: ip,
    txt: value_5
  });
  var value_7 = value_3.publish({
    name: value_4,
    type: "http",
    port: 80,
    host: ip,
    txt: value_5
  });
  value_6.on("error", function (arg1_3) {
    logger.warn("error publishing Control4 bonjour service: ", arg1_3.message);
  });
  value_7.on("error", function (arg1_4) {
    logger.warn("error publishing " + value_4 + " bonjour service: ", arg1_4.message);
  });
  var mdns_2 = value_3._server.mdns;
  mdns_2.on("query", function (arg1_5, arg2_3) {
    var value_8 = arg1_5.questions[0];
    if (!value_8) {
      return;
    }
    var value_9 = value_8.name.toLowerCase();
    if (value_9 === "control4.local") {
      logger.info("mdns responding to a query for ", value_9, " with ", ip);
      mdns_2.respond([{
        name: value_9,
        type: "A",
        class: 1,
        flush: true,
        ttl: 5,
        data: ip
      }, {
        name: value_4,
        type: "A",
        class: 1,
        flush: true,
        ttl: 5,
        data: ip
      }]);
    }
    if (value_9 === value_4 + ".local") {
      logger.info("mdns responding to a query for ", value_9, " with ", ip);
      mdns_2.respond([{
        name: value_9,
        type: "A",
        class: 1,
        ttl: 5,
        flush: true,
        data: ip
      }]);
    }
  });
}
