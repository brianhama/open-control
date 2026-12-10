// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var router = require("express").Router();
var Promise = require("bluebird");
var logger = null;
exports = module.exports;
exports.init = function () {
  logger = require("./logger");
  var experiences = require("./experiences");
  router.use("/", experiences.init());
  experiences = require("./favorites");
  router.use("/favorites", experiences.init());
  return router;
};
