// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var http = require("http");
var events = require("events");
var Promise = require("bluebird");
var fs = Promise.promisifyAll(require("fs-extra"));
var child_process = Promise.promisifyAll(require("child_process"));
var Path = require("path");
var ev = null;
var logger = null;
var config = null;
exports = module.exports = new events.EventEmitter();
var beginningOfMemoryFile = true;
var gcMemoryEvery = 60;
var logMemoryEvery = 5;
var maxMemoryLogSize = 50;
var lastPruneTime = 0;
var gcTimerID;
var logTimerID;
var memoryJsonLocation;
exports.init = function () {
  ev = require("./eventSubscriptions");
  logger = require("./logger");
  config = require("./config");
  setupRoutes();
  memoryJsonLocation = Path.join(config.get("brokerTempPath"), "memory.json");
  fs.writeFileSync(memoryJsonLocation, "");
  gcTimerID = setTimeout(gcTimer, 20000);
  logTimerID = setTimeout(logTimer, 20000);
  gcMemoryEvery = config.get("gcMemoryEvery") || 60;
  return router;
};
function logTimer() {
  if (lastPruneTime == 0) lastPruneTime = Date.now();
  var value = Date.now() - lastPruneTime;
  if (value > 5 * 1000 * 60) {
    lastPruneTime = Date.now();
    fs.stat(memoryJsonLocation, function (arg1, arg2) {
      if (process.platform != "win32" && arg2.size / 1024 > maxMemoryLogSize) {
        logger.info("memory file greater than 10kb.  Pruning.");
        child_process.exec("awk '(NR-1)%2==0' " + memoryJsonLocation + " > " + memoryJsonLocation + ".tmp; mv " + memoryJsonLocation + ".tmp " + memoryJsonLocation, function (arg1_2, arg2_2, arg3) {
          logger.info("Reduced memory.json filesize by half.");
          logMemoryEvery = logMemoryEvery * 2;
          exports.emit("logMemoryEveryChange", logMemoryEvery);
          logger.info("logMemoryEvery changed to: ", logMemoryEvery);
        });
      }
    });
  }
  var value_2 = process.memoryUsage();
  var value_3 = "";
  if (!beginningOfMemoryFile) {
    value_3 = ",";
  }
  beginningOfMemoryFile = false;
  var value_4 = {
    rss: value_2.rss,
    heapUsed: value_2.heapUsed,
    heapTotal: value_2.heapTotal,
    external: value_2.external,
    arrayBuffers: value_2.arrayBuffers,
    date: Date().toString()
  };
  value_3 = value_3 + JSON.stringify(value_4) + "\n";
  fs.appendFileSync(memoryJsonLocation, value_3);
  exports.emit("memory", value_4);
  clearTimeout(logTimerID);
  logTimerID = setTimeout(logTimer, logMemoryEvery * 1000);
}
function gcTimer() {
  if (typeof gc != "undefined") {
    gc();
    clearTimeout(gcTimerID);
    gcTimerID = setTimeout(gcTimer, gcMemoryEvery * 1000);
  }
}
function setupRoutes() {
  exports.check = function () {};
  router.get("/tracker/memory", function (req, res) {
    var value_5 = null;
    var SUBSCRIPTIONCLIENT_2 = req.query.SUBSCRIPTIONCLIENT;
    if (SUBSCRIPTIONCLIENT_2) {
      var value_5 = ev.addSubscription({
        route: req.baseUrl + req.path,
        url: req.originalUrl
      });
      var subscriptionId_2 = value_5.initSubscription(req);
      var callback = function (arg1_3) {
        value_5.emitToClient(arg1_3);
      };
      var callback_2 = function (arg1_4) {
        value_5.emitToClient({
          logMemoryEveryChange: true
        });
      };
      value_5.on("end", function () {
        logger.info("Ending memory subscription");
        exports.removeListener("memory", callback);
        exports.removeListener("logMemoryEveryChange", callback_2);
      });
      value_5.on("start", function () {
        logger.info("Starting memory subscription");
        exports.on("memory", callback);
        exports.on("logMemoryEveryChange", callback_2);
      });
      value_5.init(SUBSCRIPTIONCLIENT_2);
      res.send({
        subscriptionId: subscriptionId_2
      });
    } else {
      var value_6 = fs.createReadStream(memoryJsonLocation);
      res.setHeader("Content-Type", "application/json");
      res.write("[\n");
      value_6.pipe(res, {
        end: false
      });
      value_6.on("end", function () {
        res.end("]\n");
      });
    }
  });
  router.get("/tracker/memory/html", function (req_2, res_2) {
    res_2.locals.query = req_2.query;
    res_2.render("memory", {
      title: "memory",
      open: "<*",
      close: "*>"
    });
  });
}
