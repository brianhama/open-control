// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var _ = require("lodash");
var rh = require("./routeHelper.js");
var sift = require("sift");
var Promise = require("bluebird");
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
function setupRoutes() {
  exports.categoryRoutes.get("/disabled", function (req, res) {
    var value_2 = sift(req.locals.thisProxyRoute.q, director.ItemTable);
    Promise.map(value_2, function (arg1) {
      return dsdc(arg1.id, "GET_CONTROLLER_DISABLED", {}).then(function (arg1_2) {
        var value_3 = rh.parseXML(arg1_2);
        return {
          id: arg1.id,
          disabled: value_3.c4soap.result[1]
        };
      });
    }).then(function (arg1_3) {
      res.send(arg1_3);
    }).catch(function (error_2) {
      res.status(500).send({
        error: error_2.message
      });
    });
  });
  exports.categoryDeviceRoutes.get("/disabled", function (req_2, res_2) {
    dsdc(req_2.locals.deviceId, "GET_CONTROLLER_DISABLED", {}).then(function (arg1_4) {
      var value_4 = rh.parseXML(arg1_4);
      return {
        id: req_2.locals.deviceId,
        disabled: value_4.c4soap.result[1]
      };
    }).then(function (arg1_5) {
      res_2.send(arg1_5);
    }).catch(function (error_3) {
      res_2.status(500).send({
        error: error_3.message
      });
    });
  });
  exports.categoryDeviceRoutes.get("/learnIR", function (req_3, res_3) {
    var value_5 = null;
    var SUBSCRIPTIONCLIENT_2 = req_3.query.SUBSCRIPTIONCLIENT;
    var optionalQueryParam = rh.getOptionalQueryParam(req_3.query.IR_PASS, undefined);
    if (SUBSCRIPTIONCLIENT_2) {
      var value_5 = ev.addSubscription({
        route: req_3.baseUrl + req_3.path,
        url: req_3.originalUrl
      });
      var subscriptionId_2 = value_5.initSubscription(req_3);
      value_5.addEvent({
        kind: "OnDataToUI",
        id: Number(req_3.locals.deviceId)
      });
      value_5.on("OnDataToUI", function (arg1_6) {
        if (arg1_6 && arg1_6.data && arg1_6.data.devicecommand) {
          var devicecommand_2 = arg1_6.data.devicecommand;
          var param_2 = devicecommand_2.params.param;
          if (!Array.isArray(param_2)) param_2 = [param_2];
          if (devicecommand_2.command == "IRCODE_LEARNED") value_5.emitToClient({
            Learned: param_2[0].value.static
          });
          if (devicecommand_2.command == "IRCODE_FREQCHANGED") value_5.emitToClient({
            Frequency: param_2[0].value.static
          });
        }
      });
      value_5.on("end", function () {
        dsdc(req_3.locals.deviceId, "STOP_IR_LEARN", {});
      });
      value_5.on("start", function () {
        Promise.delay(1).then(function () {
          if (optionalQueryParam) return dsdc(req_3.locals.deviceId, "ENABLE_IR_PASS", {}); else return dsdc(req_3.locals.deviceId, "DISABLE_IR_PASS", {});
        }).then(function () {
          return dsdc(req_3.locals.deviceId, "START_IR_LEARN", {});
        });
      });
      value_5.init(SUBSCRIPTIONCLIENT_2);
      res_3.send({
        subscriptionId: subscriptionId_2
      });
    } else {
      res_3.status(400).send({
        error: "Requires subscription."
      });
    }
  });
  exports.categoryDeviceRoutes.get("/learnIR/html", function (req_4, res_4) {
    res_4.locals.query = req_4.query;
    res_4.render("learnIR", {
      open: "<*",
      close: "*>",
      controllerId: req_4.locals.deviceId
    });
  });
}
