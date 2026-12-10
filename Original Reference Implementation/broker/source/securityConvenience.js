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
var dashboardConvenience;
var q;
exports.categoryRoutes = require("express").Router();
exports.categoryDeviceRoutes = require("express").Router();
exports.init = function (directorArg, itemsRoutesArg, sysmanArg, evArg, loggerArg, configArg, qArg) {
  ev = evArg;
  director = directorArg;
  itemsRoutes = itemsRoutesArg;
  sysman = sysmanArg;
  logger = loggerArg;
  config = configArg;
  q = qArg;
  dashboardConvenience = require("./dashboardConvenience.js");
  setupRoutes();
  if (!dsdc) dsdc = Promise.promisify(director.sendDeviceCommand);
};
exports.securityStatus = function () {
  return itemsRoutes.siftAndParseVariables({}, q);
};
function setupRoutes() {
  dashboardConvenience.registerDashboardTile({
    name: "SecurityStatus",
    desc: "Overview of security variables in project",
    params: {},
    handler: exports.securityStatus
  });
}
