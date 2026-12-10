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
var Joi = require("joi");
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var itemsRoutes = null;
exports.init = function () {
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  setupRoutes();
  return router;
};
function setupRoutes() {
  var value = Path.join(config.get("brokerTempPath"), "fileUpload");
  fs.removeSync(value);
  fs.ensureDirSync(value);
  function helper(arg1) {
    return fs.statAsync(arg1).then(arg1_2 => {
      let value_2 = (arg1_2.isFile() ? "file" : "") || (arg1_2.isDirectory() ? "directory" : "") || (arg1_2.isSymbolicLink() ? "symbolic" : "");
      return {
        name: Path.basename(arg1),
        size: arg1_2.size,
        mode: "0" + (arg1_2.mode & parseInt("777", 8)).toString(8),
        type: value_2,
        atimeMs: arg1_2.atimeMs,
        mtimeMs: arg1_2.mtimeMs,
        ctimeMs: arg1_2.ctimeMs,
        birthtimeMs: arg1_2.birthtimeMs
      };
    });
  }
  router.get("/(.*)", rh.requireAuth("/director-readonly"), function (req, res) {
    var decodedPath = decodeURI(req.path);
    var value_3 = rh.stringToBoolean(req.query.STATS);
    if (!Path.isAbsolute(decodedPath)) {
      res.status(400).send({
        error: "Must supply an absolute path."
      });
      return;
    }
    fs.accessAsync(decodedPath, fs.constants.F_OK).then(() => {
      helper(decodedPath).then(arg1_3 => {
        if (value_3) {
          res.send(arg1_3);
          return;
        }
        if (arg1_3.type == "directory" || arg1_3.type == "symbolic") {
          return fs.readdirAsync(decodedPath, {
            withFileTypes: true
          }).then(function (arg1_4) {
            res.send(arg1_4.map(arg1_5 => {
              let value_4 = (arg1_5.isFile() ? "file" : "") || (arg1_5.isDirectory() ? "directory" : "") || (arg1_5.isSymbolicLink() ? "symbolic" : "");
              return {
                name: arg1_5.name,
                type: value_4
              };
            }));
          }).catch(function (error_2) {
            res.status(error_2.status).send({
              error: "Problem listing directory",
              detail: error_2.toString()
            });
          });
        } else if (arg1_3.type == "file") {
          let value_5 = fs.createReadStream(decodedPath);
          value_5.pipe(res);
        }
      });
    }).catch(error_3 => {
      res.status(404).send({
        error: "requested file or directory does not exist"
      });
    });
  });
  router.put("/(.*)", rh.requireAuth("/director"), function (req_2, res_2) {
    var decodedPath_2 = decodeURI(req_2.path);
    if (!Path.isAbsolute(decodedPath_2)) {
      res_2.status(400).send({
        error: "Must supply an absolute path."
      });
      return;
    }
    var x_storage_filetype = req_2.headers["x-storage-filetype"];
    if (!x_storage_filetype) {
      x_storage_filetype = req_2.query.FILETYPE;
      if (!x_storage_filetype) {
        res_2.status(400).send({
          error: "Must supply the x-storage-filetype header"
        });
        return;
      }
    }
    x_storage_filetype = x_storage_filetype.toLowerCase();
    if (x_storage_filetype == "directory") {
      fs.ensureDirAsync(decodedPath_2).then(() => {
        res_2.send({});
      }).catch(error_4 => {
        res_2.status(400).send({
          error: "Error creating directory " + decodedPath_2 + " : " + error_4
        });
      });
    } else if (x_storage_filetype == "file") {
      var value_6 = Path.dirname(decodedPath_2);
      fs.ensureDirAsync(value_6).catch(error_5 => {
        res_2.status(400).send({
          error: "Error creating directory " + decodedPath_2 + " : " + error_5
        });
      }).then(() => {
        let value_7 = Path.join(value, Path.basename(decodedPath_2));
        logger.info("Writing file to " + value_7 + ", dest is " + value_6);
        req_2.on("end", function () {
          fs.moveAsync(value_7, decodedPath_2, {
            clobber: true
          }).then(function () {
            return fs.removeAsync(value_7);
          }).then(function () {
            res_2.send({});
          }).catch(function (error_6) {
            logger.error(error_6);
            res_2.status(500).send({
              error: "Filesystem error with " + req_2.params.filename,
              detail: error_6.toString()
            });
          });
        });
        req_2.on("error", function (arg1_6) {
          res_2.status(500).send({
            error: "Failed to write " + req_2.params.filename,
            detail: arg1_6.toString()
          });
        });
        try {
          req_2.pipe(fs.createWriteStream(value_7));
        } catch (error_7) {
          res_2.status(500).send({
            error: "Unable to write " + req_2.params.filename,
            detail: error_7.toString()
          });
        }
      }).catch(error_8 => {
        res_2.status(400).send({
          error: "unable to write to " + value_6
        });
      });
    }
  });
  router.patch("/(.*)", rh.requireAuth("/director"), function (req_3, res_3) {
    var decodedPath_3 = decodeURI(req_3.path);
    var MODE_2 = req_3.query.MODE;
    if (!MODE_2.match(/^[0-9]{3,4}$/)) {
      res_3.status(400).send({
        error: "mode must be 3 or 4 numbers per chmod"
      });
    }
    if (!Path.isAbsolute(decodedPath_3)) {
      res_3.status(400).send({
        error: "Must supply an absolute path."
      });
      return;
    }
    fs.accessAsync(decodedPath_3, fs.constants.F_OK).catch(error_9 => {
      res_3.status(404).send({
        error: "requested file or directory does not exist"
      });
    }).then(() => {
      logger.info("Changing permissions for " + decodedPath_3);
      fs.chmodAsync(decodedPath_3, MODE_2).then(function () {
        return helper(decodedPath_3).then(arg1_7 => {
          res_3.send(arg1_7);
        });
      }).catch(function (error_10) {
        res_3.status(400).send({
          error: "Problem changing permissions for " + req_3.params.filename,
          detail: error_10.toString()
        });
      });
    });
  });
  router.delete("/(.*)", rh.requireAuth("/director"), function (req_4, res_4) {
    var decodedPath_4 = decodeURI(req_4.path);
    if (!decodedPath_4) {
      res_4.status(400).send({
        error: "Must supply a path other than /"
      });
      return;
    }
    if (!Path.isAbsolute(decodedPath_4)) {
      res_4.status(400).send({
        error: "Must supply an absolute path."
      });
      return;
    }
    fs.accessAsync(decodedPath_4, fs.constants.F_OK).then(() => {
      logger.info("Deleting file at " + decodedPath_4);
      return fs.removeAsync(decodedPath_4).then(function () {
        res_4.end();
      }).catch(function (error_11) {
        res_4.status(400).send({
          error: "Problem deleting " + req_4.params.filename,
          detail: error_11.toString()
        });
      });
    }).catch(error_12 => {
      res_4.status(404).send({
        error: "requested file or directory does not exist"
      });
    });
  });
}
