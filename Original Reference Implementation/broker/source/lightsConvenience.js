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
var dashboardConvenience = null;
var q = null;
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
function setupRoutes() {
  exports.lightsOnInProject = function () {
    return itemsRoutes.siftAndParseVariables({
      $or: [{
        varName: "LIGHT_STATE"
      }, {
        varName: "LIGHT_LEVEL"
      }]
    }, q).then(function (arg1) {
      var items = [];
      _.map(arg1, function (arg1_2) {
        var value_2, value_3;
        _.each(arg1_2.variables, function (arg1_3) {
          if (arg1_3.varName == "LIGHT_STATE") value_2 = arg1_3.value;
          if (arg1_3.varName == "LIGHT_LEVEL") value_3 = arg1_3.value;
        });
        if (value_2 == 1 || value_3 > 0) {
          var value_4 = _.pick(arg1_2, "name", "id", "roomHidden", "roomName", "roomId");
          value_4.lightState = value_2;
          value_4.lightLevel = value_3;
          items.push(value_4);
        }
      });
      return items;
    });
  };
  dashboardConvenience.registerDashboardTile({
    name: "LightsOn",
    desc: "Lights on in project",
    params: {},
    handler: exports.lightsOnInProject
  });
}
