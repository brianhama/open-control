// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var Promise = require("bluebird");
var _ = require("lodash");
var ssdp = require("node-ssdp");
var router = require("express").Router();
var rh = require("./routeHelper.js");
var events = require("events");
var ev = require("./eventSubscriptions");
var config = require("./config");
var logger = require("./logger");
var client = new ssdp.Client({
  ttl: 4999
});
exports = module.exports = new events.EventEmitter();
exports.init = function () {
  client.on("response", onSsdpResponse);
  client.on("advertise-alive", onSsdpNotifyAlive);
  return router;
};
function onSsdpResponse(arg1, arg2, arg3) {
  logger.info("SSDP response from", arg1.USN, "at", arg3.address);
  onSsdpDeviceDiscovered(arg1, arg3);
}
function onSsdpNotifyAlive(arg1_2, arg2_2) {
  logger.info("SSDP notify from", arg1_2.USN, "at", arg2_2.address);
  onSsdpDeviceDiscovered(arg1_2, arg2_2);
}
function onSsdpDeviceDiscovered(arg1_3, arg2_3) {
  if (!arg1_3.USN) {
    logger.warn("Invalid SSDP device at " + JSON.stringify(arg2_3) + ", headers=" + JSON.stringify(arg1_3));
    return;
  }
  var arg1_3_2 = arg1_3;
  arg1_3_2.address = arg2_3.address;
  arg1_3_2.expiration = getExpiration(arg1_3_2["CACHE-CONTROL"]);
  exports.emit("device", arg1_3_2);
}
function getExpiration(arg1_4) {
  var value = arg1_4.match(/max\-age\s*=\s*(\d+)/);
  var value_2 = 900;
  if (value) value_2 = Number(value[1]);
  return Date.now() + value_2 * 1000;
}
exports.searchForDevices = searchForDevices = function (arg1_5) {
  if (!arg1_5) arg1_5 = "ssdp:all";
  client.search(arg1_5);
};
router.get("/devices", rh.requireAuth("/sysman-readonly"), function (req, res) {
  var value_3 = null;
  var SUBSCRIPTIONCLIENT_2 = req.query.SUBSCRIPTIONCLIENT;
  var ST_2 = req.query.ST;
  if (SUBSCRIPTIONCLIENT_2) {
    var value_3 = ev.addSubscription({
      route: req.baseUrl + req.path,
      url: req.originalUrl
    });
    var subscriptionId_2 = value_3.initSubscription(req);
    var callback = function (arg1_6) {
      if (ST_2 && ST_2 != arg1_6.ST) return;
      value_3.emitToClient(arg1_6);
    };
    value_3.on("end", function () {
      exports.removeListener("device", callback);
    });
    value_3.on("start", function () {
      searchForDevices(ST_2);
      exports.on("device", callback);
    });
    value_3.init(SUBSCRIPTIONCLIENT_2);
    res.send({
      subscriptionId: subscriptionId_2
    });
  } else {
    res.status(400).send({
      error: "subscriptionId required"
    });
  }
});
router.get("/devices/html", rh.requireAuth("/sysman-readonly"), rh.genericSubscription);
