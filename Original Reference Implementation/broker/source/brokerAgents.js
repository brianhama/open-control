// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var http = require("http");
var fs = require("fs");
var sift = require("sift");
var Path = require("path");
var Promise = require("bluebird");
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var updateService = null;
var itemsRoutes = null;
var c4zLocation = null;
exports.LoadedAgents = {};
function removeAgent(arg1) {
  if (typeof arg1.destroy == "function") arg1.destroy();
  logger.info("Flush Require cache.");
  require.cache[arg1.requirePath] = null;
  logger.info("Flush Routes:");
  for (var value = router.stack.length - 1; value >= 0; value--) {
    if (router.stack[value].handle === arg1.router) {
      logger.info("Found agent router; removing.");
      router.stack.splice(value, 1);
    }
  }
}
function LoadAgent(arg1_2) {
  return new Promise(function (resolve, reject) {
    if (!exports.LoadedAgents[arg1_2.filename]) {
      var value_2 = arg1_2.capabilities.broker_agent.trim();
      logger.info("Initializing ", arg1_2.filename, " agent code: ", value_2);
      var value_3 = Path.join(c4zLocation, arg1_2.filename.slice(0, -4), value_2);
      logger.info("looking in", value_3);
      var value_4 = require(value_3);
      try {
        value_4.requirePath = value_3;
        logger.info("Loaded agent.");
        exports.LoadedAgents[arg1_2.filename] = value_4;
        logger.info("Initializing agent.");
        var value_5 = value_4.init(c4zLocation, director, itemsRoutes, ev, logger, config);
        value_4.router = value_5;
        logger.info("Loading agent routes.");
        router.use(value_5);
        logger.info("Done.");
        resolve();
      } catch (error) {
        reject(error);
      }
    }
  });
}
function ItemDataChanged(arg1_3) {
  if (arg1_3.iditem) {
    var value_6 = director.ItemTableIndexedByDevice[arg1_3.iditem];
    if (value_6) {
      var derefValue = rh.getDerefValue("capabilities.broker_agent", value_6);
      if (derefValue) {
        var value_7 = exports.LoadedAgents[value_6.filename];
        if (value_7) {
          logger.info("Agent driver " + value_6.filename + " item data changed.  Reloading agent.");
          removeAgent(value_7);
          delete exports.LoadedAgents[value_6.filename];
          LoadAgent(value_6);
        }
      }
    }
  }
}
function ScanProject() {
  var items = [];
  var value_8 = sift({
    "capabilities.broker_agent": {
      $exists: true
    }
  }, director.ItemTable);
  Promise.map(value_8, function (arg1_4) {
    return LoadAgent(arg1_4).then(function () {
      items[arg1_4.filename] = true;
      return true;
    }).catch(function (error_2) {
      logger.info("Unable to load broker agent for " + arg1_4.name + " because ", error_2.message);
    });
  }).then(function () {
    _.each(exports.LoadedAgents, function (arg1_5, arg2) {
      if (!items[arg2]) {
        logger.info("Removing agent and routes for ", arg2);
        removeAgent(arg1_5);
        exports.LoadedAgents[arg2] = null;
        delete exports.LoadedAgents[arg2];
      }
    });
  });
}
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  c4zLocation = config.get("c4zLocation");
  director.on("bProjectParsedByBroker", ScanProject);
  director.on("OnItemDataChanged", ItemDataChanged);
  return router;
};
