// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var soap = require("soap");
var Promise = require("bluebird");
var config = require("./config");
exports.url = null;
exports.init = function () {
  exports.url = config.get("geocode.service_url");
};
exports.createClient = function (arg1) {
  Promise.try(function () {
    soap.createClient(exports.url + "?WSDL", arg1);
  }).catch(function (error) {
    arg1(error);
  });
};
