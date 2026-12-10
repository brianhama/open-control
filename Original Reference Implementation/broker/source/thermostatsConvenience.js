// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var _ = require("lodash");
var rh = require("./routeHelper.js");
var Promise = require("bluebird");
var dsdc;
var director = null;
var sysman = null;
var itemsRoutes = null;
var ev = null;
var logger = null;
var config = null;
var updateService = null;
var dashboardConvenience;
exports.categoryRoutes = require("express").Router();
exports.categoryDeviceRoutes = require("express").Router();
exports.init = function (directorArg, itemsRoutesArg, sysmanArg, evArg, loggerArg, configArg) {
  ev = evArg;
  director = directorArg;
  itemsRoutes = itemsRoutesArg;
  sysman = sysmanArg;
  logger = loggerArg;
  config = configArg;
  dashboardConvenience = require("./dashboardConvenience.js");
  setupRoutes();
  if (!dsdc) dsdc = Promise.promisify(director.sendDeviceCommand);
};
exports.climateStatus = function () {
  return itemsRoutes.siftAndParseVariables({
    $or: [{
      name: "HVAC_MODE"
    }, {
      name: "SCALE"
    }, {
      name: "TEMPERATURE_F"
    }, {
      name: "TEMPERATURE_C"
    }]
  });
};
function setupRoutes() {
  dashboardConvenience.registerDashboardTile({
    name: "ClimateStatus",
    desc: "What is the climate like",
    params: {},
    handler: exports.climateStatus
  });
}
