// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var async = require("async");
var rh = require("./routeHelper.js");
var http = require("http");
var sift = require("sift");
var ph = require("./programmingHelper.js");
var Path = require("path");
var Promise = require("bluebird");
var fs = Promise.promisifyAll(require("fs-extra"));
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var itemsRoutes = null;
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  setupRoutes();
  return router;
};
function checkAgentExists(arg1, arg2, arg3) {
  var value = director.Items.projectItems.find({
    control: "control4_agent_announcements"
  })[0];
  if (!value) {
    arg2.status(404).send({
      error: "No control4_agent_announcements agent present."
    });
    return;
  }
  if (!arg1.locals) arg1.locals = {};
  arg1.locals.deviceId = value.id;
  arg1.locals.projItem = value;
  arg3();
}
function getAnnouncements(arg1_2) {
  return director.sendDeviceCommandPromise(arg1_2, "get_announcements", {}).then(function (arg1_3) {
    var announcements_2 = rh.parser.toJson(arg1_3, {
      sanitize: false,
      object: true,
      coerce: true
    }).c4soap.announcements;
    if (announcements_2 && announcements_2.announcement) announcements_2 = announcements_2.announcement;
    if (!announcements_2) announcements_2 = [];
    if (!Array.isArray(announcements_2)) announcements_2 = [announcements_2];
    return announcements_2;
  });
}
function setupRoutes() {
  router.get("", checkAgentExists, rh.requireAuth("/director-readonly"), function (req, res) {
    getAnnouncements(req.locals.deviceId).then(function (arg1_4) {
      res.send(arg1_4);
    }).catch(function (error_2) {
      res.status(400).send({
        error: error_2
      });
    });
  });
  itemsRoutes.addEventManagerRoutes(router, checkAgentExists, "");
  router.post("/:id([0-9]+)", rh.requireAuth("/director-readonly"), checkAgentExists, function (req_2, res_2) {
    getAnnouncements(req_2.locals.deviceId).then(function (arg1_5) {
      var value_4 = _.find(arg1_5, {
        id: Number(req_2.params.id)
      });
      if (value_4) {
        director.sendDeviceCommandPromise(Number(req_2.locals.deviceId), "execute_announcement", {
          id: Number(req_2.params.id)
        }).then(function (arg1_6) {
          res_2.send({});
        });
      } else {
        res_2.status(404).send({
          error: "Announcement not found"
        });
      }
    });
  });
  router.post("/command", rh.requireAuth("/director-readonly"), checkAgentExists, itemsRoutes.getCommandParameters, function (req_3, res_3) {
    if (cmds.indexOf(req_3.locals.command) == -1) {
      res_3.status(400).send({
        error: "unsupported command"
      });
    }
    itemsRoutes.sendItemCommand(req_3, res_3);
  });
  var value_2 = Path.join(config.get("brokerTempPath"), "announcementupload");
  fs.removeSync(value_2);
  fs.ensureDirSync(value_2);
  var value_3 = config.get("announcementLocation") || "/mnt/internal/announcements";
  router.get("/files", rh.requireAuth("/director-readonly"), function (req_4, res_4) {
    if (fs.existsSync(value_3)) {
      return fs.readdirAsync(value_3).then(function (arg1_7) {
        res_4.send(arg1_7 || []);
      }).catch(function (error_3) {
        res_4.status(error_3.status).send({
          error: "Problem listing announcements ",
          detail: error_3.toString()
        });
      });
    } else {
      res_4.send([]);
    }
  });
  router.put("/files/:filename", rh.requireAuth("/director-readonly"), function (req_5, res_5) {
    var value_5 = Path.normalize(req_5.params.filename).replace(/^(\.\.[\/\\])+/, "");
    var value_6 = Path.join(value_2, value_5);
    var value_7 = Path.join(value_3, value_5);
    if (value_7) {
      logger.info("Writing announcement to " + value_6 + ", dest is " + value_7);
      req_5.on("end", function () {
        fs.copyAsync(value_6, value_7, {
          clobber: true
        }).then(function () {
          return fs.removeAsync(value_6);
        }).then(function () {
          res_5.send({});
        }).catch(function (error_4) {
          logger.error(error_4);
          res_5.status(500).send({
            error: "Filesystem error with " + req_5.params.filename,
            detail: error_4.toString()
          });
        });
      });
      req_5.on("error", function (arg1_8) {
        res_5.status(500).send({
          error: "Failed to write " + req_5.params.filename,
          detail: arg1_8.toString()
        });
      });
      try {
        req_5.pipe(fs.createWriteStream(value_6));
      } catch (error_5) {
        res_5.status(500).send({
          error: "Unable to write " + req_5.params.filename,
          detail: error_5.toString()
        });
      }
    } else {
      res_5.status(400).send({
        error: "unable to write to " + value_7
      });
    }
  });
  router.delete("/files/:filename", rh.requireAuth("/director-readonly"), function (req_6, res_6) {
    var value_8 = Path.normalize(req_6.params.filename).replace(/^(\.\.[\/\\])+/, "");
    var value_9 = Path.join(value_3, value_8);
    if (value_9) {
      logger.info("Deleting announcement " + value_9);
      fs.unlinkAsync(value_9).then(function () {
        res_6.end();
      }).catch(function (error_6) {
        res_6.status(400).send({
          error: "Problem deleting " + req_6.params.filename,
          detail: error_6.toString()
        });
      });
    } else {
      res_6.status(400).send({
        error: req_6.params.filename + " is not a .c4i or .c4z file"
      });
    }
  });
}
