// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var soap = require("soap");
var Promise = require("bluebird");
var config = require("./config");
exports.broadcastSearchTypesV2 = {
  ALL: "ALL",
  CABLE: "CABLE",
  SATELLITE: "SATELLITE",
  DIRECTV: "SATELLITE",
  DISH: "SATELLITE",
  SATELLITE_VIDEO: "SATELLITE",
  OFF_AIR_BROADCAST: "OFF_AIR_BROADCAST"
};
exports.broadcastSearchTypesV1 = {
  AM: "AM",
  FM: "FM",
  XM: "XM",
  SIRIUS: "SIRIUS"
};
exports.url = null;
exports.init = function () {
  exports.url = config.get("media.access_url");
  if (exports.url) {
    exports.urlV1 = exports.url.replace(/2_0/, "1_0");
  }
};
exports.createClient = function (arg1) {
  Promise.try(function () {
    soap.createClient(exports.url + "?WSDL", arg1);
  }).catch(function (error) {
    arg1(error);
  });
};
exports.createClientV1 = function (arg1_2) {
  Promise.try(function () {
    soap.createClient(exports.urlV1 + "?WSDL", arg1_2);
  }).catch(function (error_2) {
    arg1_2(error_2);
  });
};
