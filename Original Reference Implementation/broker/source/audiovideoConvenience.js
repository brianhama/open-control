// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var _ = require("lodash");
var rh = require("./routeHelper.js");
var exec = require("child_process").exec;
var path = require("path");
var Promise = require("bluebird");
var fs = require("fs");
var dsdc;
var director = null;
var sysman = null;
var itemsRoutes = null;
var ev = null;
var logger = null;
var config = null;
var updateService = null;
exports.categoryRoutes = require("express").Router();
exports.categoryDeviceRoutes = require("express").Router();
exports.init = function (directorArg, itemsRoutesArg, sysmanArg, evArg, loggerArg, configArg) {
  ev = evArg;
  director = directorArg;
  itemsRoutes = itemsRoutesArg;
  sysman = sysmanArg;
  logger = loggerArg;
  config = configArg;
  setupRoutes();
  if (!dsdc) dsdc = Promise.promisify(director.sendDeviceCommand);
};
function setupRoutes() {}
