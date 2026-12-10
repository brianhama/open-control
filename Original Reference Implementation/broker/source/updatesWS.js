// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var soap = require("soap");
var Promise = require("bluebird");
var config = require("./config");
exports.url = null;
exports.init = function () {
  exports.url = config.get("updatemanager.update_url");
};
exports.createClient = function (arg1, arg2) {
  Promise.try(function () {
    soap.createClient(exports.url + "?WSDL", {
      endpoint: arg1
    }, arg2);
  }).catch(function (error) {
    arg2(error);
  });
};
