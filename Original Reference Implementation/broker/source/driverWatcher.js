// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var router = require("express").Router();
var rh = require("./routeHelper.js");
var Promise = require("bluebird");
var fs = Promise.promisifyAll(require("fs-extra"));
var Path = require("path");
var os = require("os");
var sift = require("sift");
var _ = require("lodash");
var chokidar = require("chokidar");
var crypto = require("crypto");
var zlib = Promise.promisifyAll(require("zlib"));
var child_process = Promise.promisifyAll(require("child_process"));
var config = require("./config");
var queueAndThrottle = require("./queueAndThrottle.js");
var request = require("request");
var director = require("./director");
var Joi = require("joi");
var NodeCache = require("node-cache");
var logger;
var status;
var _driversByFilename = {};
var c4iLocation;
var c4zLocation;
var c4iMonitor;
var c4zMonitor;
var cacheLocation = Path.join(config.get("brokerTempPath"), "driverWatcherCache.json.gz");
var cacheWriteDelay = 10000;
var cacheWriteTimer = null;
var brokerVersion = "";
if (!Path.isAbsolute) {
  Path.isAbsolute = function (arg1) {
    return Path.resolve(arg1) == Path.normalize(arg1);
  };
}
exports.init = function () {
  logger = require("./logger");
  status = require("./status");
  c4iLocation = config.get("c4iLocation");
  c4zLocation = config.get("c4zLocation");
  exports.monitor();
  setupRoutes();
  return router;
};
exports.monitor = function () {
  try {
    logger.info("Creating c4i monitor");
    const value_2 = chokidar.watch(c4iLocation, {
      persistent: true,
      ignoreInitial: true,
      depth: 0,
      awaitWriteFinish: {
        stabilityThreshold: 2000,
        pollInterval: 100
      }
    });
    logger.info("Created c4i monitor");
    value_2.on("add", parseC4iFileForMonitor);
    value_2.on("change", parseC4iFileForMonitor);
    value_2.on("unlink", removeDriverInfo);
    logger.info("Creating c4z monitor");
    const value_3 = chokidar.watch(c4zLocation, {
      persistent: true,
      ignoreInitial: true,
      depth: 0,
      awaitWriteFinish: {
        stabilityThreshold: 2000,
        pollInterval: 100
      }
    });
    logger.info("Created c4z monitor");
    value_3.on("add", parseC4zFileForMonitor);
    value_3.on("change", parseC4zFileForMonitor);
    value_3.on("unlink", removeDriverInfo);
  } catch (error_2) {
    logger.error("Monitor" + error_2);
  }
};
function writeDriverWatcherCache() {
  if (cacheWriteTimer) {
    clearTimeout(cacheWriteTimer);
  }
  cacheWriteTimer = setTimeout(function () {
    zlib.gzipAsync(JSON.stringify({
      brokerVersion: brokerVersion,
      driversByFilename: _driversByFilename
    })).then(function (arg1_2) {
      return fs.writeFileAsync(cacheLocation, arg1_2);
    }).then(function () {
      logger.info("Driver cache written to " + cacheLocation);
    }).catch(function (error_3) {
      logger.warn("Error writing driver cache, detail: " + error_3);
    }).finally(function () {
      cacheWriteTimer = null;
    });
  }, cacheWriteDelay);
}
function parseC4iFileForMonitor(arg1_3) {
  logger.info("Monitoring c4i " + arg1_3 + " for cache");
  parseC4iFile(arg1_3).then(function () {
    return writeDriverWatcherCache();
  }).catch(function (error_4) {
    logger.warn(error_4);
  });
}
function parseC4zFileForMonitor(arg1_4) {
  logger.info("Monitoring c4z " + arg1_4 + " for cache");
  parseC4zFile(arg1_4).then(function () {
    return writeDriverWatcherCache();
  }).catch(function (error_5) {
    logger.warn(error_5);
  });
}
function parseC4iFile(arg1_5) {
  var value_4 = Path.basename(arg1_5);
  if (value_4.match(/\.c4i$/)) {
    return fs.readFileAsync(arg1_5).then(function (arg1_6) {
      var value_5 = crypto.createHash("md5");
      value_5.update(arg1_6);
      var value_6 = value_5.digest("hex");
      var value_7 = _driversByFilename[value_4];
      if (value_7 && value_7.md5sum == value_6) {
        return;
      } else {
        var value_8 = parseDriverInfo(value_4, arg1_6);
        if (value_8) {
          value_8.md5sum = value_6;
          _driversByFilename[value_4] = value_8;
          return;
        } else {
          throw new Error("Unable to parse the contents of " + value_4);
        }
      }
    }).catch(function (error_6) {
      _driversByFilename[value_4] = undefined;
      delete _driversByFilename[value_4];
      throw new Error(error_6);
    });
  } else {
    return Promise.resolve();
  }
}
exports.getC4zDriverXml = function (arg1_7) {
  return new Promise(function (resolve_2, reject) {
    var items = [];
    var value_9 = child_process.spawn(config.get("unzipExecutable"), ["-p", arg1_7, "driver.xml", "www/c4driversupport.xml"]);
    value_9.on("error", function (arg1_8) {
      logger.error("Failed to start unzip process.", arg1_8);
      reject(arg1_8.message);
    });
    value_9.stdout.on("data", function (arg1_9) {
      items.push(arg1_9.toString("utf8"));
    });
    value_9.on("close", function (arg1_10) {
      if (arg1_10 !== 0 && arg1_10 != 11) {
        logger.error("Unzip exited with code " + arg1_10);
        reject(new Error("Unzip exited with code " + arg1_10));
        return;
      }
      resolve_2(items.join(""));
    });
  });
};
function parseC4zFile(arg1_11) {
  logger.info("Parsing c4z file " + arg1_11);
  var value_10 = Path.basename(arg1_11);
  if (value_10.match(/\.c4z$/)) {
    var value_11 = fs.createReadStream(getAbsoluteDriverPath(value_10));
    var Promise_2 = new Promise(function (resolve_3, reject_2) {
      var value_12 = crypto.createHash("md5");
      value_12.setEncoding("hex");
      value_11.on("end", function () {
        value_12.end();
        resolve_3(value_12.read());
      });
      value_11.on("error", reject_2);
      value_12.on("error", reject_2);
      value_11.pipe(value_12);
    });
    var c4zDriverXml = exports.getC4zDriverXml(arg1_11);
    return Promise.join(Promise_2, c4zDriverXml, function (md5sumArg, arg2) {
      var value_13 = _driversByFilename[value_10];
      if (value_13 && value_13.md5sum == md5sumArg) {
        return;
      } else {
        var value_14 = parseDriverInfo(value_10, arg2);
        if (value_14) {
          value_14.md5sum = md5sumArg;
          _driversByFilename[value_10] = value_14;
          return;
        } else {
          throw new Error("Unable to parse the contents of " + value_10);
        }
      }
    }).catch(function (error_7) {
      _driversByFilename[value_10] = undefined;
      delete _driversByFilename[value_10];
      throw new Error(error_7);
    });
  } else {
    return Promise.resolve();
  }
}
function removeDriverInfo(arg1_12) {
  logger.info("Removed " + arg1_12 + " from driver cache");
  var value_15 = Path.basename(arg1_12);
  if (_driversByFilename[value_15]) {
    _driversByFilename[value_15] = undefined;
    delete _driversByFilename[value_15];
  }
  return writeDriverWatcherCache();
}
var scanAllDriversWorker = function (arg1_13) {
  var value_16 = 0;
  var value_17 = 0;
  var value_18 = 0;
  var items_2 = [];
  var value_19 = 0;
  fs.readFileAsync("brokerversion.txt", "utf8").then(function (arg1_14) {
    brokerVersion = arg1_14.trim();
  }).catch(function (error_8) {
    logger.warn("Unable to read broker version for driverWatcher.");
  }).then(function () {
    return fs.readFileAsync(cacheLocation);
  }).then(function (arg1_15) {
    return zlib.gunzipAsync(arg1_15);
  }).then(function (arg1_16) {
    return JSON.parse(arg1_16);
  }).catch(function (error_9) {
    logger.info("Regenerating driver cache, reason: " + error_9);
    return null;
  }).then(function (arg1_17) {
    if (arg1_17) {
      if (!arg1_17.brokerVersion || arg1_17.brokerVersion != brokerVersion) {
        logger.info("Driver cache is from previous version of broker, regenerating cache.");
        _driversByFilename = {};
      } else {
        logger.info("Loaded driver cache from " + cacheLocation);
        _driversByFilename = arg1_17.driversByFilename;
        items_2 = Object.keys(arg1_17.driversByFilename);
        value_18 = items_2.length;
      }
    } else {
      _driversByFilename = {};
    }
    return fs.readdirAsync(c4iLocation);
  }).then(function (arg1_18) {
    var items_3 = _.filter(arg1_18, function (arg1_19) {
      return arg1_19.indexOf(".c4i") != -1;
    });
    value_18 += items_3.length;
    return Promise.resolve(items_3);
  }).map(function (arg1_20) {
    status.updateProgressThrottled("driverCacheProgress", value_17, value_18);
    return parseC4iFile(Path.join(c4iLocation, arg1_20)).then(function () {
      _.pull(items_2, arg1_20);
      value_17++;
    }).catch(function (error_10) {
      logger.error("Error scanning driver " + arg1_20 + ", error was " + error_10);
      value_16++;
    });
  }, {
    concurrency: 1
  }).then(function () {
    return fs.readdirAsync(c4zLocation);
  }).then(function (arg1_21) {
    var items_4 = _.filter(arg1_21, function (arg1_22) {
      return arg1_22.indexOf(".c4z") != -1;
    });
    value_18 += items_4.length;
    return Promise.resolve(items_4);
  }).map(function (arg1_23) {
    status.updateProgressThrottled("driverCacheProgress", value_17, value_18);
    return parseC4zFile(Path.join(c4zLocation, arg1_23)).then(function () {
      _.pull(items_2, arg1_23);
      value_17++;
    }).catch(function (error_11) {
      if (error_11) {
        logger.error("Error scanning driver " + arg1_23 + ", error was " + error_11);
        value_16++;
      }
    });
  }, {
    concurrency: 1
  }).then(function () {
    _.each(items_2, function (arg1_24) {
      logger.info("Removing " + arg1_24 + " from driver list, no longer on disk");
      _driversByFilename[arg1_24] = undefined;
      delete _driversByFilename[arg1_24];
    });
    logger.info("Completed driver scanning with " + value_17 + " drivers and " + value_16 + " errors.");
    driverScanningComplete = true;
    return writeDriverWatcherCache();
  }).then(function () {
    status.updateProgressThrottled("driverCacheProgress", 1, 1);
    arg1_13();
  }).catch(function (error_12) {
    arg1_13(error_12);
    logger.error("Error scanning drivers: " + error_12);
  });
};
var scanAllDriversThrottled = queueAndThrottle.cache({
  cachedFunction: scanAllDriversWorker,
  cacheTimeout: -1,
  cacheName: "scanAllDriversCache"
});
var driverScanningComplete = false;
exports.scanDriversMiddleWare = function (arg1_25, arg2_2, arg3) {
  if (driverScanningComplete) {
    return arg3();
  } else {
    logger.info("Scanning drivers called by route middleware.");
    scanAllDriversThrottled.enqueue().then(arg3);
  }
};
exports.scanAllDrivers = function () {
  return Promise.resolve().then(function () {
    if (driverScanningComplete) {
      return;
    } else {
      logger.info("Scanning drivers called by broker.");
      return scanAllDriversThrottled.enqueue();
    }
  });
};
function parseDriverInfo(arg1_26, arg2_3) {
  var value_20;
  try {
    value_20 = rh.parser.toJson("<xml>" + arg2_3 + "</xml>", {
      sanitize: false,
      object: true,
      excludeTags: rh.ItemExcludeFlags
    }).xml;
  } catch (error_13) {
    logger.error("Unable to parse driver ", arg1_26);
    return;
  }
  if (!value_20) return null;
  var devicedata_2 = value_20.devicedata;
  var c4driversupport_2 = value_20.c4driversupport;
  if (c4driversupport_2 && c4driversupport_2.certified) {
    devicedata_2.certified = c4driversupport_2.certified.certified_level.$t;
    devicedata_2.certified_date = c4driversupport_2.certified.certified_date.$t;
    devicedata_2.certified_message = c4driversupport_2.certified.certified_message.$t;
  }
  var value_21 = {
    name: devicedata_2.name,
    filename: arg1_26,
    version: devicedata_2.version ? parseInt(devicedata_2.version) : 0,
    manufacturer: devicedata_2.manufacturer ? devicedata_2.manufacturer : "Control4",
    model: devicedata_2.model,
    creator: devicedata_2.creator,
    created: devicedata_2.created,
    modified: devicedata_2.modified,
    certified: !!devicedata_2.certified,
    control: devicedata_2.control,
    controlMethod: devicedata_2.controlmethod,
    minimumOSVersion: devicedata_2.minimum_os_version,
    proxies: [],
    isCombo: devicedata_2.hasOwnProperty("combo") && devicedata_2.combo != "false",
    isProxy: false,
    isAgent: devicedata_2.hasOwnProperty("agent") ? devicedata_2.agent : false
  };
  if (devicedata_2.proxy) {
    if (typeof devicedata_2.proxy == "string") {
      value_21.proxies = [{
        proxy: devicedata_2.proxy
      }];
    } else {
      var value_22 = devicedata_2.proxy.name || "";
      value_21.proxies = [{
        proxy: devicedata_2.proxy.$t,
        name: value_22
      }];
    }
    value_21.primaryProxy = value_21.proxies[0].proxy;
  } else if (devicedata_2.proxies && devicedata_2.proxies.proxy) {
    if (!Array.isArray(devicedata_2.proxies.proxy)) {
      devicedata_2.proxies.proxy = [devicedata_2.proxies.proxy];
    }
    for (var value_23 = 0; value_23 < devicedata_2.proxies.proxy.length; value_23++) {
      if (typeof devicedata_2.proxies.proxy[value_23] == "string") {
        value_21.proxies.push({
          proxy: devicedata_2.proxies.proxy[value_23]
        });
      } else {
        var value_22 = devicedata_2.proxies.proxy[value_23].name;
        value_21.proxies.push({
          proxy: devicedata_2.proxies.proxy[value_23].$t,
          name: value_22
        });
      }
    }
    value_21.primaryProxy = value_21.proxies[0].proxy;
  } else if (devicedata_2.proxy === "") {
    value_21.isProxy = true;
    value_21.primaryProxy = "";
  } else {
    value_21.primaryProxy = "";
  }
  if (!value_21.hasOwnProperty("combo") && arg1_26.substring(0, arg1_26.indexOf(".")) == value_21.proxies[0]) {
    value_21.isCombo = true;
  }
  if (devicedata_2.search_type) {
    if (typeof devicedata_2.search_type == "string") {
      value_21.searchTypes = [devicedata_2.search_type];
    } else {
      value_21.searchTypes = [devicedata_2.search_type.$t];
    }
  } else if (devicedata_2.search_types && devicedata_2.search_types.type) {
    if (!Array.isArray(devicedata_2.search_types.type)) {
      if (typeof devicedata_2.search_types.type == "string") {
        value_21.searchTypes = [devicedata_2.search_types.type];
      } else {
        value_21.searchTypes = [devicedata_2.search_types.type.$t];
      }
    } else {
      value_21.searchTypes = devicedata_2.search_types.type;
    }
  }
  if (devicedata_2.OnlineCategory) {
    value_21.category = devicedata_2.OnlineCategory;
  } else if (value_21.primaryProxy) {
    value_21.category = value_21.primaryProxy;
  }
  if (devicedata_2.certified) {
    JSON.stringify(devicedata_2.certified);
  }
  if (devicedata_2.certified && devicedata_2.certified.date) {
    value_21.certifiedDate = devicedata_2.certified.date;
  }
  if (devicedata_2.replaces && devicedata_2.replaces.replace) {
    if (!Array.isArray(devicedata_2.replaces.replace)) {
      value_21.replaces = [devicedata_2.replaces.replace];
    } else {
      value_21.replaces = devicedata_2.replaces.replace;
    }
  }
  return value_21;
}
exports.getLocalDrivers = function (arg1_27, arg2_4) {
  var value_24 = _.values(_driversByFilename);
  if (arg1_27) {
    value_24 = sift(arg1_27, value_24);
  }
  if (arg2_4 && arg2_4.length) {
    var items_5 = [];
    for (var value_25 = 0; value_25 < value_24.length; value_25++) {
      items_5.push(_.pick(value_24[value_25], arg2_4));
    }
    value_24 = items_5;
  }
  return value_24;
};
exports.getLocalDriversBySearchType = function (arg1_28) {
  return exports.getLocalDrivers({
    searchTypes: {
      $elemMatch: arg1_28
    }
  });
};
exports.getDriverInfo = function (arg1_29) {
  return _driversByFilename[arg1_29];
};
exports.addDriverContents = function (arg1_30, arg2_5) {
  var value_26 = getAbsoluteDriverPath(arg1_30);
  if (value_26) {
    return fs.writeFileAsync(value_26, arg2_5);
  } else {
    throw new Error("Driver " + arg1_30 + " must be a .c4i or .c4z file");
  }
};
exports.addDriverFile = function (arg1_31) {
  var value_27 = getAbsoluteDriverPath(Path.basename(arg1_31));
  if (value_27) {
    return fs.copyAsync(arg1_31, value_27, {
      clobber: true
    });
  } else {
    throw new Error("Driver at " + arg1_31 + " must be a .c4i or .c4z file");
  }
};
function getAbsoluteDriverPath(arg1_32) {
  var value_28 = null;
  if (arg1_32.match(/\.c4i$/i)) {
    var value_29 = arg1_32.replace(/\.c4i$/i, ".c4i");
    value_28 = Path.join(c4iLocation, value_29);
  } else if (arg1_32.match(/\.c4z$/i)) {
    var value_29 = arg1_32.replace(/\.c4z$/i, ".c4z");
    value_28 = Path.join(c4zLocation, value_29);
  }
  return value_28;
}
function setupRoutes() {
  router.use(exports.scanDriversMiddleWare);
  router.get("", rh.requireAuth("/director-readonly"), rh.parseQ, function (req, res) {
    res.send(exports.getLocalDrivers(req.locals.q, req.locals.fl));
  });
  router.get("/:filename/info", rh.requireAuth("/director-readonly"), function (req_2, res_2) {
    if (_driversByFilename[req_2.params.filename]) {
      res_2.send(JSON.stringify(_driversByFilename[req_2.params.filename], null, "    "));
    } else {
      res_2.sendStatus(404);
    }
  });
  router.get("/:filename", rh.requireAuth("/director-readonly"), function (req_3, res_3) {
    var value_33 = getAbsoluteDriverPath(req_3.params.filename);
    if (value_33) {
      res_3.sendFile(value_33, {}, function (arg1_33) {
        if (arg1_33) {
          logger.warn("Error sending file:", arg1_33);
          res_3.status(arg1_33.status).end();
        }
      });
    } else {
      res_3.status(400).send({
        error: req_3.params.filename + " is not a .c4i or .c4z file"
      });
    }
  });
  router.get("/:filename/json", rh.requireAuth("/director-readonly"), function (req_4, res_4) {
    var value_34 = getAbsoluteDriverPath(req_4.params.filename);
    if (value_34) {
      if (fs.existsSync(value_34)) {
        fs.readFile(value_34, "utf8", function (arg1_34, arg2_6) {
          if (arg1_34) throw arg1_34;
          res_4.header({
            "content-type": "application/json"
          });
          let value_35 = rh.parser.toJson(arg2_6, {
            sanitize: true,
            object: true,
            coerce: true,
            reversible: true,
            arrayNotation: true
          });
          res_4.send(value_35);
        });
      } else {
        res_4.sendStatus(404);
      }
    } else {
      res_4.status(400).send({
        error: req_4.params.filename + " is not a .c4i or .c4z file"
      });
    }
  });
  router.post("/:filename/json", rh.requireAuth("/director-readonly"), function (req_5, res_5) {
    var value_36 = getAbsoluteDriverPath(req_5.params.filename);
    var value_37 = rh.stringToBoolean(req_5.query.FORCE);
    if (!value_37 && fs.existsSync(value_36)) {
      res_5.status(400).send({
        error: "file exists.  use query option force=true to overwrite."
      });
      return;
    }
    if (value_36) {
      var value_38 = rh.parser.toXml(req_5.body, {
        sanitize: true
      });
      fs.writeFile(value_36, value_38, function (arg1_35) {
        if (arg1_35) {
          res_5.status(400).send({
            error: arg1_35.message
          });
        }
        res_5.send({});
      });
    } else {
      res_5.status(400).send({
        error: req_5.params.filename + " is not a .c4i or .c4z file"
      });
    }
  });
  router.get("/:filename/xml", rh.requireAuth("/director-readonly"), function (req_6, res_6) {
    var value_39 = getAbsoluteDriverPath(req_6.params.filename);
    if (value_39) {
      if (fs.existsSync(value_39)) {
        fs.readFile(value_39, "utf8", function (arg1_36, arg2_7) {
          if (arg1_36) throw arg1_36;
          res_6.header({
            "content-type": "text/xml"
          });
          res_6.send(arg2_7);
        });
      } else {
        res_6.sendStatus(404);
      }
    } else {
      res_6.status(400).send({
        error: req_6.params.filename + " is not a .c4i or .c4z file"
      });
    }
  });
  router.post("/json2xml", rh.requireAuth("/director-readonly"), function (req_7, res_7) {
    var value_40 = rh.parser.toXml(req_7.body, {
      sanitize: true
    });
    res_7.send(value_40);
  });
  router.put("/evaluate", rh.requireAuth("/director"), function (req_8, res_8) {
    var keys_2 = Joi.object().keys({
      cur_driver_file: Joi.string().required(),
      new_driver_file: Joi.string().required(),
      new_driver_xml: Joi.string().required()
    });
    var value_41 = Joi.validate(req_8.body, keys_2);
    if (value_41.error) {
      res_8.status(400).send({
        error: value_41.error.message
      });
      return;
    }
    return helper_2(req_8.body.new_driver_xml, req_8.body.new_driver_file, req_8.body.cur_driver_file).then(arg1_37 => {
      res_8.send(arg1_37);
    });
  });
  router.put("/:filename", rh.requireAuth("/director"), function (req_9, res_9) {
    var value_42 = Path.join(value_30, req_9.params.filename);
    var value_43 = getAbsoluteDriverPath(req_9.params.filename);
    if (value_43) {
      logger.info("Writing to " + value_42 + ", dest is " + value_43);
      req_9.on("error", function (arg1_38) {
        logger.error(JSON.stringify(arg1_38));
        res_9.status(500).send({
          error: "Failed to write " + req_9.params.filename,
          detail: arg1_38.toString()
        });
      });
      var value_44;
      try {
        value_44 = req_9.pipe(fs.createWriteStream(value_42));
      } catch (error_14) {
        logger.error(JSON.stringify(error));
        res_9.status(500).send({
          error: "Unable to write " + req_9.params.filename,
          detail: error_14.toString()
        });
      }
      value_44.on("finish", function () {
        fs.copyAsync(value_42, value_43, {
          clobber: true
        }).catch(function (error_15) {
          logger.error(JSON.stringify(error_15));
          res_9.status(500).send({
            error: "Filesystem error with " + req_9.params.filename,
            detail: error_15.toString()
          });
        }).then(function () {
          return fs.removeAsync(value_42);
        }).catch(function (error_16) {
          logger.error(JSON.stringify(error_16));
          res_9.status(500).send({
            error: "Filesystem error with " + req_9.params.filename,
            detail: error_16.toString()
          });
        }).then(function () {
          res_9.end();
        }).catch(function (error_17) {
          logger.error(JSON.stringify(error_17));
          res_9.status(500).send({
            error: "Filesystem error with " + req_9.params.filename,
            detail: error_17.toString()
          });
        });
      });
    } else {
      res_9.status(400).send({
        error: req_9.params.filename + " is not a .c4i or .c4z file"
      });
    }
  });
  var value_30 = Path.join(config.get("brokerTempPath"), "driverupload");
  fs.removeSync(value_30);
  fs.ensureDirSync(value_30);
  var value_31 = Path.join(config.get("brokerTempPath"), "driverdownload");
  fs.removeSync(value_31);
  fs.ensureDirSync(value_31);
  var NodeCache_2 = new NodeCache({
    useClones: false,
    stdTTL: 300,
    checkperiod: 10
  });
  NodeCache_2.on("expired", function (arg1_39, arg2_8) {
    logger.info("Driver download cache file expired: ", arg1_39, " removing ", arg2_8.filepath);
    fs.removeAsync(arg2_8.filepath);
  });
  function helper(arg1_40, arg2_9) {
    var value_45 = director.Items.projectItems.find({
      control: "control4_agent_driverupdate"
    })[0];
    let value_47 = "";
    for (let value_48 of arg1_40) {
      value_47 = value_47 + ("                    <driver_name>" + value_48 + "</driver_name>\n");
    }
    var value_46 = {
      restart_director: arg2_9 ? "true" : "false",
      driver_files: {
        type: "STRING",
        value: "\n                <driver_files>\n                    <driver>\n                        " + value_47 + "\n                    </driver>\n                </driver_files>"
      }
    };
    if (arg2_9) {
      return new Promise(function (resolve_4, reject_3) {
        var value_49 = rh.onWithTimeout(director, "OnSystemShutDown", function (arg1_41) {
          value_49({
            clear: true,
            removeListener: true
          });
          resolve_4();
        }, function (arg1_42) {
          reject_3(new Error({
            error: "Error Restarting Director"
          }));
        }, 10000);
        director.sendDeviceCommandPromise(value_45.id, "UPDATE_DRIVERS", value_46);
      });
    } else return director.sendDeviceCommandPromise(value_45.id, "UPDATE_DRIVERS", value_46);
  }
  function helper_2(arg1_43, arg2_10, arg3_2) {
    var value_50 = {
      cur_driver_files: {
        type: "STRING",
        value: "\n            <drivers>\n                <driver>\n                    <cur_driver_file>" + arg3_2 + "</cur_driver_file>\n                    <new_driver_file>" + arg2_10 + "</new_driver_file>\n                    <new_driver_xml>" + arg1_43.encodeHTML() + "</new_driver_xml>\n                </driver>\n            </drivers>"
      }
    };
    var value_51 = director.Items.projectItems.find({
      control: "control4_agent_driverupdate"
    })[0];
    return director.sendDeviceCommandPromise(value_51.id, "EVALUATE_DRIVER", value_50).then(arg1_44 => {
      let value_52 = rh.trimResponseXMLArray(arg1_44, "drivers.driver");
      if (!Array.isArray(value_52)) throw new Error("Error calling EVALUATE_DRIVER: " + arg1_44);
      return value_52[0];
    });
  }
  function helper_3(arg1_45, arg2_11, arg3_3, arg4, arg5, arg6) {
    return exports.getC4zDriverXml(arg1_45).then(arg1_46 => {
      return helper_2(arg1_46, Path.basename(arg2_11), Path.basename(arg2_11));
    }).then(arg1_47 => {
      if (arg3_3) return arg1_47;
      return fs.copyAsync(arg1_45, arg2_11, {
        clobber: arg6
      }).then(function () {
        if (arg4) {
          return helper([Path.basename(arg2_11)], arg5).then(function () {
            return arg1_47;
          });
        } else {
          return arg1_47;
        }
      });
    });
  }
  router.post("/restart_director", rh.requireAuth("/director"), function (req_10, res_10) {
    return helper(["dummy.c4i"], true).then(arg1_48 => {
      res_10.send(arg1_48);
    });
  });
  var multer = require("multer");
  var value_32 = multer.diskStorage({
    destination: value_30,
    filename: function (arg1_49, arg2_12, arg3_4) {
      arg3_4(null, Date.now() + Path.extname(arg2_12.originalname));
    }
  });
  router.post("/:filename", rh.requireAuth("/director"), multer({
    storage: value_32
  }).single("file"), function (req_11, res_11) {
    var value_53 = false;
    var value_54 = false;
    var value_55 = false;
    var value_56 = true;
    if (req_11.body && req_11.body.url) {
      var url_2 = req_11.body.url;
      value_53 = rh.stringToBoolean(req_11.body.updateProjectC4i);
      value_54 = rh.stringToBoolean(req_11.body.restartDirector);
      value_55 = rh.stringToBoolean(req_11.body.evaluateOnly);
      if (req_11.body.hasOwnProperty("forceOverwrite")) value_56 = rh.stringToBoolean(req_11.body.forceOverwrite);
      var value_57 = Path.join(value_31, req_11.params.filename);
      var value_58 = getAbsoluteDriverPath(req_11.params.filename);
      NodeCache_2.get(url_2, function (arg1_50, arg2_13) {
        var value_59 = {
          url: url_2
        };
        if (arg2_13) value_59.headers = {
          "if-none-match": arg2_13.etag
        };
        var callback = function () {
          logger.info("Downloaded " + req_11.params.filename + " to " + value_57);
          return helper_3(value_57, value_58, value_55, value_53, value_54, value_56).then(function (arg1_51) {
            res_11.send(arg1_51);
          }).catch(function (error_18) {
            res_11.status(500).send({
              error: "Filesystem error with " + req_11.params.filename,
              detail: error_18.toString()
            });
          });
        };
        var value_60 = request.get(value_59).on("response", function (arg1_52) {
          let value_61 = {};
          value_61.etag = arg1_52.headers.etag;
          value_61.filepath = value_57;
          NodeCache_2.set(url_2, value_61, function (arg1_53, arg2_14) {
            logger.info("added ", url_2, " to driver download cache.");
          });
          if (arg1_52.statusCode == 200) {
            value_60.pipe(fs.createWriteStream(value_57)).on("finish", function () {
              return callback();
            });
          } else if (arg1_52.statusCode == 304) {
            return callback();
          } else {
            logger.warn("Unable to download " + url_2 + " returned " + arg1_52.statusCode);
            NodeCache_2.del(url_2);
            throw new Error("Unable to download " + url_2 + " returned " + arg1_52.statusCode);
          }
        });
      });
    } else if (req_11.file) {
      var value_57 = req_11.file.path;
      value_53 = rh.stringToBoolean(req_11.body.updateProjectC4i);
      value_54 = rh.stringToBoolean(req_11.body.restartDirector);
      value_55 = rh.stringToBoolean(req_11.body.evaluateOnly);
      if (req_11.body.forceOverwrite != undefined) value_56 = rh.stringToBoolean(req_11.body.forceOverwrite);
      var value_58 = getAbsoluteDriverPath(req_11.params.filename);
      if (value_58) {
        logger.info("Writing to " + value_57 + ", dest is " + value_58);
        return helper_3(value_57, value_58, value_55, value_53, value_54, value_56).then(function (arg1_54) {
          res_11.send(arg1_54);
        }).catch(function (error_19) {
          res_11.status(500).send({
            error: "Filesystem error with " + req_11.params.filename,
            detail: error_19.toString()
          });
        });
      } else {
        res_11.status(400).send({
          error: req_11.params.filename + " is not a .c4i or .c4z file"
        });
      }
    } else {
      res_11.status(400).send({
        error: "file key is missing from request"
      });
    }
  });
  router.delete("/:filename", rh.requireAuth("/director"), function (req_12, res_12) {
    var value_62 = getAbsoluteDriverPath(decodeURI(req_12.params.filename));
    logger.info("Removing driver " + value_62);
    if (value_62) {
      fs.unlinkAsync(value_62).then(function () {
        var value_63 = value_62.match(/(.*)\.c4z$/);
        if (value_63 && value_63[1]) {
          return fs.removeAsync(value_63[1]);
        } else {
          return;
        }
      }).then(function () {
        res_12.end();
      }).catch(function (error_20) {
        res_12.status(400).send(error_20);
      });
    } else {
      res_12.status(400).send({
        error: req_12.params.filename + " is not a .c4i or .c4z file"
      });
    }
  });
}
