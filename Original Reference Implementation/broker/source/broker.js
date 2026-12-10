// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
const {performance, PerformanceObserver} = require("perf_hooks");
performance.mark("startup-begin");
var measuredStartup = false;
var util = require("util");
var querystring = require("querystring");
var Promise = require("bluebird");
var fs = Promise.promisifyAll(require("fs-extra"));
var os = require("os");
var _ = require("lodash");
var express = require("express");
var jwt = require("jsonwebtoken");
var jwtVerifyAsync = Promise.promisify(jwt.verify);
var crypto = require("crypto");
const stats = require("./stats");
var engine = require("ejs-mate");
var async = require("async");
var sift = require("sift");
var rh = require("./routeHelper");
var smbclient = require("./smbclient");
var http = require("http");
var https = require("https");
var tls = require("tls");
var child_process = Promise.promisifyAll(require("child_process"));
var Path = require("path");
var queueAndThrottle = require("./queueAndThrottle.js");
var request = Promise.promisifyAll(require("request"));
var url = require("url");
const config = require("./config");
const logger = require("./logger");
var x509 = require("@fidm/x509");
var ev = require("./eventSubscriptions");
var disconnectedSince = null;
var profilerAgent = null;
var director = require("./director");
var ph = require("./programmingHelper");
var status;
var driver;
var driverWatcher;
var sysman;
var zserver;
var wsConvenience;
var ssdp;
var storage;
var clientCaCerts = [];
var clientConnected = {};
var router = express.Router();
var httpServer;
var app;
var httpSockets = [];
var gUncaughtExceptionThrottleTID = null;
var gUncaughtExceptionCount = 0;
var brokerVersion = null;
var brokerVersionDate = null;
var requestQueue;
if (!String.prototype.format) {
  String.prototype.format = function () {
    var Array_2 = new Array(arguments.length);
    for (var value = 0; value < Array_2.length; ++value) {
      Array_2[value] = arguments[value];
    }
    return this.replace(/{(\d+)}/g, function (arg1, arg2) {
      return typeof Array_2[arg2] != "undefined" ? Array_2[arg2] : arg1;
    });
  };
}
function getBrokerVersion() {
  var value_2 = null;
  try {
    value_2 = fs.readFileSync("brokerversion.txt", "utf8").trim();
  } catch (error_2) {
    logger.warn("Unable to read brokerversion.txt!", error_2);
  }
  return value_2;
}
function getBrokerVersionDate() {
  var value_3 = null;
  try {
    value_3 = fs.readFileSync("brokerversiondate.txt", "utf8").trim();
  } catch (error_3) {
    logger.warn("Unable to read brokerversiondate.txt!", error_3);
  }
  return value_3;
}
function reniceBroker() {
  var value_4 = config.get("niceLevel");
  if (value_4 && process.platform == "linux") {
    logger.info("Renicing to " + value_4);
    return fs.readdirAsync("/proc/" + process.pid + "/task").map(function (arg1_2) {
      return new Promise(function (resolve_2, reject_2) {
        var value_5 = child_process.spawn("renice", ["-n", value_4, arg1_2]);
        value_5.on("close", function (arg1_3) {
          if (arg1_3 !== 0) {
            return reject_2(new Error("Renice exited with status " + arg1_3));
          } else {
            resolve_2();
          }
        });
      });
    }, {
      concurrency: 1
    });
  } else {
    return Promise.resolve();
  }
}
function setupProcessHandlers() {
  function helper(arg1_4) {
    logger.error("Got " + arg1_4 + ". Attempting to shutdown gracefully.");
    stats.increment(arg1_4);
    stats.flushQueue();
    setTimeout(function () {
      process.exit();
    }, 1000);
  }
  ["SIGINT", "SIGQUIT"].forEach(function (arg1_5) {
    process.on(arg1_5, function () {
      helper(arg1_5);
    });
  });
  process.on("beforeExit", arg1_6 => {
    stats.increment("exit");
    stats.flushQueue();
    logger.error("About to exit with code: " + arg1_6);
    process.exit(0);
  });
  process.on("unhandledRejection", (arg1_7, arg2_2) => {
    logger.warn("unhandledRejection", JSON.stringify(arg1_7));
    if (typeof arg1_7 == "object") arg1_7.brokerVersion = brokerVersion; else arg1_7 = {
      version: brokerVersion,
      reason: arg1_7
    };
    stats.sendJsonText("unhandledRejection", JSON.stringify(arg1_7), "o");
  });
  process.on("uncaughtException", function (arg1_8) {
    if (typeof arg1_8 == "object") arg1_8.brokerVersion = brokerVersion; else arg1_8 = {
      version: brokerVersion,
      err: arg1_8
    };
    stats.sendJsonText("uncaughtException", JSON.stringify(arg1_8), "o");
    clearTimeout(gUncaughtExceptionThrottleTID);
    gUncaughtExceptionCount++;
    logger.error(arg1_8);
    if (gUncaughtExceptionCount > 5) {
      logger.error("received more than 5 exceptions in 10 seconds; exiting the process and allowing sysman to restart us");
      process.exit();
    }
    gUncaughtExceptionThrottleTID = setTimeout(function () {
      gUncaughtExceptionCount = 0;
    }, 10000);
  });
  process.on("SIGHUP", function (arg1_9) {
    console.log("Got SIGHUP signal.");
    try {
      var value_6 = String(fs.readFileSync("/proc/" + process.pid + "/stat")).split(" ");
      if (value_6 && value_6.length > 3 && value_6[3] === "1") {
        console.log("This process has become orphaned, exit cleanly and let broker restart from sysman.");
        process.exit();
      }
    } catch (error_4) {}
  });
}
function checkUpdateInfo() {
  if (fs.existsSync("/etc/um-state")) {
    logger.info("Checking for outdated update-info file...");
    sysman.Versions(function (arg1_10, arg2_3) {
      if (arg1_10) {
        logger.error("Error checking update info: ", arg1_10.message);
        return;
      }
      var umstate_2 = rh.parseXML(fs.readFileSync("/etc/um-state", "utf8")).umstate;
      var value_7 = umstate_2.packagesdir + "update-info_" + umstate_2.softwareversion;
      if (fs.existsSync(value_7)) {
        var value_8 = String(fs.readFileSync(value_7, "utf8"));
        var value_9 = value_8.match(/<filename>(c4-node-mods_.+?)<\/filename>/)[1];
        var value_10 = value_9.match(/c4-node-mods_(.+?)_/)[1];
        if (value_10 == arg2_3["c4-node-mods"]) {
          logger.info("The update-info file is up to date.");
        } else {
          var value_11 = value_9.replace(/c4-node-mods_.+?_/, "c4-node-mods_" + arg2_3["c4-node-mods"] + "_");
          if (fs.existsSync("/packages/" + value_11)) {
            logger.info("Updating the update-info file to reference " + value_11);
            var RegExp_2 = new RegExp(/<filename>c4-node-mods_.+?<\/filename>([\s\S]*?)<filesize>.*?<\/filesize>([\s\S]*?)<md5sum>.*?<\/md5sum>/m);
            value_8 = value_8.replace(RegExp_2, "<filename>" + value_11 + "</filename>$1" + "<filesize>" + fs.statSync("/packages/" + value_11).size + "</filesize>$2" + "<md5sum>" + String(fs.readFileSync("/packages/" + value_11 + ".md5sum")).split(" ").shift() + "</md5sum>");
            fs.writeFileSync(value_7, value_8);
          } else {
            logger.warn("Unable to find file /packages/" + value_11);
          }
        }
      } else {
        logger.info("No update-info file to modify.");
      }
    });
  } else {
    logger.info("No /etc/um-state file, cannot check for outdated update-info.");
  }
}
function getServerCertificate(arg1_11) {
  var value_12 = null;
  var value_13 = config.get("inContainer");
  return fs.readFileAsync(arg1_11, "utf8").catch(function (error_5) {
    Promise.resolve(null);
  }).then(function (value_12Arg) {
    if (value_12Arg) {
      value_12 = value_12Arg;
      if (process.platform == "win32" || process.platform == "darwin" || !value_13) {
        var value_14 = x509.Certificate.fromPEM(value_12.split("-----BEGIN PRIVATE KEY-----")[0]);
        var Date_2 = new Date();
        if (value_14.validTo < Date_2) {
          logger.error("Certificate at " + arg1_11 + " is expired.");
          value_12 = null;
          return fs.unlinkAsync(arg1_11);
        }
      }
    }
  }).then(function () {
    if (value_12) {
      return Promise.resolve(value_12);
    } else if (process.platform == "darwin" || process.env.DISPLAY) {
      logger.info("Generating new " + arg1_11);
      return child_process.execAsync("openssl req -new -x509 -nodes -sha1 -days 1095 -newkey rsa:1024 -keyout server.key " + "-subj \"/C=US/ST=Utah/L=Draper/O=Control4/OU=Controller Certificates/CN=" + os.hostname() + "/\" " + "-out server.cert").then(function () {
        return child_process.execAsync("cat server.cert server.key > server.pem");
      }).then(function () {
        return fs.unlinkAsync("server.cert");
      }).then(function () {
        return fs.unlinkAsync("server.key");
      }).then(function () {
        return fs.readFileAsync(arg1_11, "utf8");
      });
    } else if (process.platform == "win32") {
      logger.info("Generating new " + arg1_11);
      var value_15 = Path.join(config.get("appdataBrokerPath"), "server.cert");
      var value_16 = Path.join(config.get("appdataBrokerPath"), "server.key");
      return child_process.execAsync("..\\RemoteAccess\\bin\\openssl.exe req -new -x509 -nodes -sha1 -days 1095 -newkey rsa:1024 -keyout \"" + value_16 + "\" " + "-subj \"/C=US/ST=Utah/L=Draper/O=Control4/OU=Controller Certificates/CN=" + os.hostname() + "/\" " + "-out \"" + value_15 + "\" -config \"..\\RemoteAccess\\config\\openssl.cfg\"").then(function () {
        return fs.ensureDirAsync(Path.parse(arg1_11).dir);
      }).then(function () {
        return child_process.execAsync("type \"" + value_15 + "\" \"" + value_16 + "\" > \"" + arg1_11 + "\"");
      }).then(function () {
        return fs.unlinkAsync(value_15);
      }).then(function () {
        return fs.unlinkAsync(value_16);
      }).then(function () {
        return fs.readFileAsync(arg1_11, "utf8");
      });
    } else {
      logger.error("Unable to load cert file: ", arg1_11);
      return Promise.reject("The file " + arg1_11 + " does not exist");
    }
  });
}
function initializeBroker() {
  app = express();
  app.all("(.*)", function (req_2, res_2, next_2) {
    if (req_2.headers.origin) {
      res_2.header("Access-Control-Allow-Origin", req_2.headers.origin);
    } else {
      res_2.header("Access-Control-Allow-Origin", "*");
    }
    res_2.header("Access-Control-Allow-Methods", "PUT, GET, POST, DELETE");
    res_2.header("Access-Control-Allow-Headers", "Origin, X-Requested-With, Content-Type, Accept,  Authorization");
    res_2.header("Cache-Control", "no-cache, private");
    if (req_2 && req_2.socket && req_2.socket.setTimeout) {
      req_2.socket.setTimeout(600 * 1000);
    }
    if (req_2.method === "OPTIONS") {
      res_2.writeHead(204);
      res_2.end();
    } else {
      next_2();
    }
  });
  app.use("/www", express.static("/mnt/internal/www", {
    etag: false
  }));
  app.use("/static", express.static(__dirname + "/www", {}));
  app.use("/scripts", express.static(__dirname + "/scripts", {}));
  var body_parser = require("body-parser");
  app.use(body_parser.json({
    limit: "50mb"
  }));
  app.use(router);
  router.use(authenticateJwt);
  ssdp = require("./ssdp.js");
  app.use("/api/v1/ssdp", ssdp.init());
  sysman = require("./sysman.js");
  app.use("/api/v1/sysman", sysman.init());
  storage = require("./storage.js");
  app.use("/api/v1/storage", storage.init());
  return fs.readFileAsync(config.get("api.cert_file")).then(function (arg1_12) {
    var value_17 = String(arg1_12);
    if (value_17) {
      clientCaCerts = value_17.match(/-----BEGIN CERTIFICATE-----[^-]*-----END CERTIFICATE-----/g);
    } else {
      throw new Error("Unable to load file: " + config.get("api.cert_file"));
    }
  }).then(function () {
    return checkUpdateInfo();
  }).then(function () {
    return configureHttpApp();
  }).then(function () {
    var value_18 = config.get("httpsCert");
    if (config.get("appdataBrokerPath")) value_18 = Path.join(config.get("appdataBrokerPath"), value_18);
    var value_19 = {
      key: "",
      cert: "",
      ca: ""
    };
    return getServerCertificate(value_18).then(function (keyArg) {
      if (keyArg) {
        logger.info("HTTPS: using controller certs.");
        value_19.key = keyArg;
        value_19.cert = keyArg;
        clientCaCerts.push(keyArg);
        config.set("httpsCertContent", keyArg);
        if (config.get("https")) {
          value_19.rejectUnauthorized = false;
          value_19.requestCert = true;
          if (fs.existsSync("..\\Director\\clientca.pem")) {
            value_19.ca = fs.readFileSync("..\\Director\\clientca.pem", "utf8").match(/-----BEGIN CERTIFICATE-----[^-]*-----END CERTIFICATE-----/g);
          } else {
            if (config.get("httpsCaCert")) value_19.ca = fs.readFileSync(config.get("httpsCaCert"), "utf8").match(/-----BEGIN CERTIFICATE-----[^-]*-----END CERTIFICATE-----/g);
            ;
          }
          httpServer = https.createServer(value_19, app);
        } else {
          httpServer = http.createServer(app);
        }
      } else {
        throw new Error("Unable to start HTTPS server without a valid " + value_18);
      }
    });
  }).then(function () {
    httpServer.listen(config.get("serverPort"), config.get("serverIp")).on("listening", function () {
      logger.info("Listening on " + httpServer.address().address + ":" + httpServer.address().port + "...");
      var value_20 = config.get("runAsGroup");
      if (value_20) {
        process.setgid(value_20);
        logger.info("Changed to group of " + value_20);
      }
      var value_21 = config.get("runAsUser");
      if (value_21) {
        process.setuid(value_21);
        logger.info("Changed to user of " + value_21);
      }
    });
    httpServer = httpServer.on("connection", function (arg1_13) {
      httpSockets.push(arg1_13);
      arg1_13.on("close", function (arg1_14) {
        httpSockets.splice(httpSockets.indexOf(arg1_14), 1);
      });
    });
    if (process.platform == "win32" || config.get("inContainer")) {
      if (config.get("https")) {
        app.use("/driver", function (req_3, res_3, next_3) {
          req_3.url = req_3.url.replace(new RegExp("^/([^/]+)/(.*)$"), "/c4z/$1/www/$2");
          app.handle(req_3, res_3, next_3);
        });
        app.use("/c4z", express.static(Path.resolve(config.get("c4zLocation")), {
          maxAge: 30
        }));
      }
    }
    ev.initializeEventStream(httpServer, app);
  });
}
var alreadySetUpRoutes = false;
function setupRoutes() {
  if (alreadySetUpRoutes) return;
  alreadySetUpRoutes = true;
  setTimeout(driverWatcher.scanAllDrivers, 60 * 1000);
  let value_22 = express.Router();
  value_22.use(director.router);
  driver = require("./driver.js");
  value_22.use("/api/v1/drivers", driver.init());
  var projectRoutes = require("./projectRoutes.js");
  value_22.use("", projectRoutes.init());
  var dashboardConvenience = require("./dashboardConvenience.js");
  value_22.use("/api/v1/dashboard", dashboardConvenience.init());
  var itemsRoutes = require("./itemsRoutes.js");
  value_22.use("", itemsRoutes.init());
  var proxyConvenience = require("./proxyConvenience.js");
  value_22.use("/api/v1/categories", proxyConvenience.init());
  var roomsConvenience = require("./roomsConvenience.js");
  value_22.use("/api/v1/rooms", roomsConvenience.init());
  var locationsConvenience = require("./locationsConvenience.js");
  value_22.use("/api/v1/locations", locationsConvenience.init());
  var mediamanagerConvenience = require("./mediamanagerConvenience.js");
  value_22.use("/api/v1/media_manager", mediamanagerConvenience.init());
  var mediaSessionsConvenience = require("./mediaSessionsConvenience.js");
  value_22.use("/api/v1/media_sessions", mediaSessionsConvenience.init());
  var agents = require("./agents.js");
  value_22.use("/api/v1/agents", agents.init());
  var brokerAgents = require("./brokerAgents.js");
  value_22.use("/api/v1/agents/broker", brokerAgents.init());
  exports.traverseRoutes405(app.router);
  exports.traverseRoutes405(value_22);
  app.use(value_22);
  app.all("(.*)", exports.send405);
  app.use(function (arg1_15, req_4, arg3, arg4) {
    logger.error(arg1_15.message, arg1_15.stack);
    if (typeof arg1_15 == "object") {
      arg1_15.route = req_4.baseUrl + req_4.path;
      arg1_15.url = req_4.originalUrl;
      arg1_15.brokerVersion = brokerVersion;
    } else arg1_15 = {
      version: brokerVersion,
      route: req_4.baseUrl + req_4.path,
      url: req_4.originalUrl,
      e: arg1_15
    };
    stats.sendJsonText("routeException", JSON.stringify(arg1_15), "o");
    arg3.status(500).send({
      error: JSON.stringify(arg1_15.message),
      details: JSON.stringify(arg1_15.stack)
    });
  });
}
function authenticateJwt(req_5, arg2_4, arg3_2) {
  var value_23 = null;
  if (req_5.headers.authorization && req_5.headers.authorization.indexOf("Bearer ") === 0) {
    value_23 = req_5.headers.authorization.substr(7);
  } else if (req_5.query.JWT) {
    value_23 = req_5.query.JWT;
  } else if (wsConvenience.developerModeToken) {
    value_23 = wsConvenience.developerModeToken;
  }
  if (value_23) {
    checkJwt(value_23, function (jwtAuthenticatedArg, jwtDecodedArg) {
      arg2_4.locals.jwtAuthenticated = jwtAuthenticatedArg;
      arg2_4.locals.jwtCantValidate = !config.get("systemCommonName");
      if (jwtAuthenticatedArg) {
        arg2_4.locals.jwt = value_23;
        arg2_4.locals.jwtDecoded = jwtDecodedArg;
        arg3_2();
      } else {
        if (value_23 == wsConvenience.developerModeToken) {
          wsConvenience.developerModeToken = null;
          arg3_2();
        } else {
          arg2_4.status(401).send({
            error: "Unauthorized",
            details: "Expired or invalid token"
          });
        }
      }
    });
  } else {
    arg2_4.locals.jwtMissing = true;
    arg3_2();
  }
}
const NodeCache = require("node-cache");
const jwtCache = new NodeCache();
var checkConnectivityCache = queueAndThrottle.cacheWithArgs({
  cachedFunction: checkConnectivity,
  cacheName: "checkConnectivity",
  cacheTimeout: 60 * 1000
});
function checkJwt(arg1_16, arg2_5) {
  var items = [];
  var value_24 = false;
  var value_25 = null;
  if (!arg1_16) {
    arg2_5(value_24, value_25);
    return;
  }
  var value_26;
  value_25 = jwtCache.get(arg1_16);
  var value_27 = false;
  if (value_25) {
    value_26 = Promise.resolve();
    value_27 = true;
  } else value_26 = Promise.each(clientCaCerts, function (arg1_17) {
    return jwtVerifyAsync(arg1_16, arg1_17).then(function (value_25Arg) {
      value_25 = value_25Arg;
    }).catch(function (error_6) {
      items.push(error_6.message);
      if (error_6.name == "TokenExpiredError") {
        return checkConnectivityCache.enqueue().then(function (arg1_18) {
          if (!arg1_18) {
            value_25 = jwt.decode(arg1_16);
          } else {
            throw error_6;
          }
        });
      }
    });
  });
  value_26.then(function (arg1_19) {
    var value_28 = new Date().getTime() / 1000;
    var value_29 = value_25 && value_25.CommonName == config.get("systemCommonName");
    value_24 = value_25 && value_29;
    if (value_24 && !value_27) {
      jwtCache.set(arg1_16, value_25, value_25.exp - value_28);
    }
    arg2_5(value_24, value_25);
  }).catch(function (error_7) {
    logger.warn("JWT verify error: " + items.join(", "));
    value_25 = false;
    arg2_5(value_24, value_25);
  });
}
function checkConnectivity() {
  logger.info("Received expired JWT.");
  return new Promise(function (resolve_3, reject_3) {
    var value_30 = url.parse(config.get("locator.service_url"));
    var value_31 = value_30.protocol + "//" + value_30.hostname + "/locator/v1/rest/locations";
    logger.info("Checking locator url: " + value_31);
    return request.getAsync({
      url: value_31,
      json: true,
      timeout: 5000
    }).then(function (arg1_20) {
      if (arg1_20.body.hasOwnProperty("c4ServerEndpoint")) {
        logger.info("Received expired JWT - Controller is connected.");
        resolve_3(true);
      } else {
        resolve_3(false);
      }
    }).catch(function (error_8) {
      logger.warn("Controller appears to be offline.");
      resolve_3(false);
    });
  });
}
function configureHttpApp() {
  app.disable("etag");
  app.set("views", __dirname + "/views");
  app.engine("ejs", engine);
  app.set("view engine", "ejs");
  app.set("view options", {
    pretty: true,
    openDelimiter: "<",
    closeDelimiter: ">",
    delimiter: "*"
  });
  app.set("views", Path.join(__dirname, "views"));
  app.set("json spaces", 1);
  app.set("query parser", function (arg1_21, arg2_6) {
    var value_37 = {};
    var value_38 = querystring.parse(arg1_21, arg2_6);
    for (var value_39 in value_38) {
      var value_40 = value_38[value_39];
      value_37[value_39.toUpperCase()] = value_40;
    }
    return value_37;
  });
  app.disable("x-powered-by");
  var value_32 = config.get("logFullRequests");
  var value_33 = 0;
  router.use(function (req_6, arg2_7, arg3_3) {
    memoryTracker.check();
    var value_41 = "";
    if (logger.levels[logger.level] >= 4) {
      if (value_32) value_41 = " : " + JSON.stringify(req_6.body); else {
        value_41 = JSON.stringify(req_6.body);
        if (value_41.length > 80) value_41 = value_41.substr(0, 80) + " ...";
      }
    }
    req_6.reqId = value_33++;
    var value_42 = req_6.headers["x-real-ip"] || "";
    var value_43 = value_41.replace(/password\".+?\"(.+?)\"/gi, function (arg1_22, arg2_8) {
      return arg1_22.replace(arg2_8, "********");
    });
    if (value_32) logger.info("incoming request: ", req_6.reqId, value_42, req_6.method, req_6.originalUrl, value_43); else logger.info("incoming request: ", req_6.reqId, value_42, req_6.method, req_6.originalUrl.substr(0, 160), value_43);
    const timestamp = Date.now();
    req_6.startProcessing = timestamp;
    function helper_7(arg1_23) {
      var timestamp_2 = Date.now();
      var value_44 = timestamp_2 - timestamp;
      var value_45 = req_6.startProcessing - timestamp;
      var statusCode_2 = arg2_7.statusCode;
      var value_46 = req_6.originalUrl.split(/\?/)[0];
      var value_47, value_48, value_49;
      if (arg2_7 && arg2_7.locals && arg2_7.locals.jwtDecoded) {
        value_47 = arg2_7.locals.jwtDecoded.UserName;
        value_48 = arg2_7.locals.jwtDecoded.A;
        value_49 = arg2_7.locals.jwtDecoded.U;
      }
      var value_50 = {
        url: value_46,
        elapsed: value_44,
        status: statusCode_2,
        delay: value_45,
        method: req_6.method,
        username: value_47,
        account: value_48,
        userid: value_49,
        reqId: req_6.reqId
      };
      if (arg2_7.routeMetaData) value_50.routeMetaData = arg2_7.routeMetaData;
      stats.sendJsonText("http_request", JSON.stringify(value_50), "o");
      logger.perflog.log({
        level: "broker",
        entryType: "broker-" + arg1_23,
        reqId: req_6.reqId,
        start: timestamp,
        end: timestamp_2,
        elapsed: value_44,
        content: req_6.method + " " + value_46.substr(0, 160) + " " + value_41
      });
      if (arg1_23 == "close") stats.increment("http_close"); else if (arg1_23 == "abort") stats.increment("http_abort"); else stats.increment("http_" + statusCode_2);
    }
    arg2_7.once("finish", function () {
      helper_7("finish");
    });
    arg2_7.once("close", function () {
      helper_7("close");
    });
    req_6.once("abort", function () {
      helper_7("abort");
    });
    arg3_3();
  });
  router.get("/reinit", rh.requireAuth("/director"), function (req_7, res_4) {
    res_4.send("ReInitializing.");
    reinitializeBroker();
  });
  router.get("/api/v1/gc", function (req_8, res_5) {
    gc();
    res_5.send({});
  });
  router.get("/api/v1/broker_info", function (req_9, res_6) {
    res_6.send({
      driver: config.get("primaryControllerDriver"),
      ip: config.get("localIP"),
      macAddr: config.get("systemMacAddress"),
      commonName: config.get("systemCommonName"),
      brokerVersion: brokerVersion,
      brokerVersionDate: brokerVersionDate,
      brokerPlatform: process.platform,
      systemVersion: config.get("systemVersion")
    });
  });
  router.get("/api/v1/config", rh.requireAuth("/director-readonly"), function (req_10, res_7) {
    res_7.send(config.get());
  });
  router.get("/api/v1/config/:key", rh.requireAuth("/director-readonly"), function (req_11, res_8) {
    var value_51 = {};
    value_51[req_11.params.key] = config.get(req_11.params.key);
    res_8.send(value_51);
  });
  router.put("/api/v1/config", rh.requireAuth("/director-readonly"), function (req_12, res_9) {
    for (let value_52 in req_12.body) {
      config.set(value_52, req_12.body[value_52]);
    }
    res_9.send(config.get());
  });
  router.get("/api/v1/logger/level", rh.requireAuth("/director-readonly"), function (req_13, res_10) {
    res_10.send({
      level: logger.level
    });
  });
  router.put("/api/v1/logger/level", rh.requireAuth("/director-readonly"), function (req_14, res_11) {
    if (!req_14.body.level) {
      res_11.status(400).send({
        error: "need a level parameter"
      });
      return;
    }
    logger.level = req_14.body.level;
    res_11.send({
      level: logger.level
    });
  });
  router.get("/api/v1/logger/html", function (req_15, res_12) {
    res_12.locals.query = req_15.query;
    res_12.render("logger", {
      open: "<*",
      close: "*>"
    });
  });
  router.get("/api/v1/logger/perflog", rh.requireAuth("/director-readonly"), function (req_16, res_13) {
    res_13.sendFile(Path.join(config.get("brokerTempPath"), "brokerperf.log"));
  });
  router.delete("/api/v1/logger/perflog", rh.requireAuth("/director-readonly"), function (req_17, res_14) {
    logger.clearPerflog();
    res_14.send({
      status: "deleted"
    });
  });
  router.get("/api/v1/logger/perflog/type", rh.requireAuth("/director-readonly"), function (req_18, res_15) {
    res_15.send({
      type: logger.perflog.level
    });
  });
  router.put("/api/v1/logger/perflog/type", rh.requireAuth("/director-readonly"), function (req_19, res_16) {
    if (typeof req_19.body.type == "undefined") {
      res_16.status(400).send({
        error: "need a type parameter"
      });
      return;
    }
    logger.setPerflogType(req_19.body.type);
    res_16.send({
      type: logger.perflog.level
    });
  });
  router.get("/api/v1/logger/perflog/html", function (req_20, res_17) {
    res_17.locals.query = req_20.query;
    res_17.render("perflog", {
      open: "<*",
      close: "*>"
    });
  });
  router.get("/api/v1/stats", function (req_21, res_18) {
    var value_53 = null;
    var SUBSCRIPTIONCLIENT_2 = req_21.query.SUBSCRIPTIONCLIENT;
    if (SUBSCRIPTIONCLIENT_2) {
      value_53 = ev.addSubscription({
        route: req_21.baseUrl + req_21.path,
        url: req_21.originalUrl
      });
      var subscriptionId_2 = value_53.initSubscription(req_21);
      var value_54 = 10000;
      if (req_21.query.RATE) value_54 = req_21.query.RATE * 1000;
      if (value_54 < 1000) value_54 = 1000;
      var value_55 = null;
      value_53.on("start", function () {
        logger.info("Starting stats subscription");
        value_35().then(function (arg1_24) {
          value_53.emitToClient(arg1_24);
          value_55 = setTimeout(callback_2, value_54);
        });
        var callback_2 = function () {
          value_35().then(function (arg1_25) {
            logger.debug("Sending stats to " + subscriptionId_2 + ", cpuTotal=" + arg1_25.cpuTotal);
            value_53.emitToClient(arg1_25);
            if (value_55 != null) {
              value_55 = setTimeout(callback_2, value_54);
            }
          });
        };
      });
      value_53.on("end", function () {
        logger.info("Ending stats subscription");
        clearTimeout(value_55);
        value_55 = null;
      });
      value_53.init(SUBSCRIPTIONCLIENT_2);
      res_18.send({
        subscriptionId: subscriptionId_2
      });
    } else {
      value_35().then(function (arg1_26) {
        res_18.send(arg1_26);
      }).catch(function (error_9) {
        res_18.status(500).send({
          error: error_9.message,
          stack: error_9.stack
        });
      });
    }
  });
  router.get("/api/v1/stats/html", function (req_22, res_19) {
    res_19.locals.query = req_22.query;
    res_19.render("stats", {
      open: "<*",
      close: "*>"
    });
  });
  var value_34 = queueAndThrottle.cache({
    cachedFunction: helper_2,
    cacheTimeout: 1000,
    cacheName: "updateStatsCache"
  });
  var value_35;
  exports.getStats = value_35 = function () {
    return value_34.enqueue();
  };
  function helper_2() {
    return Promise.join(helper_4(), helper_3(), helper_5(), function (arg1_27, arg2_9, arg3_4) {
      var Date_3 = new Date();
      var Date_4 = new Date(arg2_9.btime * 1000);
      var MemAvailable_2 = arg3_4.MemAvailable;
      if (!MemAvailable_2) MemAvailable_2 = arg3_4.MemFree + (arg3_4["Active(file)"] + arg3_4["Inactive(file)"] + arg3_4.SReclaimable) / 2;
      return {
        bootTime: Date_4,
        currentTime: Date_3,
        cpuTotal: arg1_27.cpuTotal,
        cpuIdle: arg1_27.idle,
        memTotal: arg3_4.MemTotal,
        memFree: arg3_4.MemAvailable,
        memUsed: arg3_4.MemTotal - MemAvailable_2
      };
    });
  }
  function helper_3() {
    return fs.readFileAsync("/proc/stat", "utf8").then(function (arg1_28) {
      var value_56 = arg1_28.split("\n");
      for (var value_57 = 0; value_57 < value_56.length; value_57++) {
        var value_58 = value_56[value_57].match(/btime\s+(\d+)/);
        if (value_58) {
          return {
            btime: value_58[1]
          };
        }
      }
      throw new Error("/proc/stat parse error: " + arg1_28);
    });
  }
  function helper_4() {
    return child_process.execAsync("top -b -n 1").then(function (arg1_29) {
      var value_59 = arg1_29.split("\n");
      for (var value_60 = 0; value_60 < value_59.length; value_60++) {
        var value_61 = value_59[value_60].match(/CPU:\s+(\S+?)% usr\s+(\S+?)% sys\s+(\S+?)% nic\s+(\S+?)% idle\s+(\S+?)% io\s+(\S+?)% irq\s+(\S+?)% sirq/);
        if (value_61) {
          var value_62 = {
            user: parseFloat(value_61[1]),
            system: parseFloat(value_61[2]),
            nice: parseFloat(value_61[3]),
            idle: parseFloat(value_61[4]),
            io: parseFloat(value_61[5]),
            irq: parseFloat(value_61[6]),
            sirq: parseFloat(value_61[7])
          };
          value_62.cpuTotal = value_62.user + value_62.system + value_62.nice + value_62.io + value_62.irq + value_62.sirq;
          return value_62;
        }
      }
      throw new Error("top parse error: " + arg1_29);
    });
  }
  function helper_5() {
    return fs.readFileAsync("/proc/meminfo", "utf8").then(function (arg1_30) {
      var value_63 = arg1_30.split("\n");
      var value_64 = {};
      for (var value_65 = 0; value_65 < value_63.length; value_65++) {
        var value_66 = value_63[value_65].match(/^(.+):\s+(\d+)/);
        if (value_66) {
          value_64[value_66[1]] = parseInt(value_66[2]);
        }
      }
      return value_64;
    });
  }
  router.post("/cgi/appstore.cgi", function (req_23, res_20) {
    var value_67 = "";
    var value_68 = req_23.originalUrl.indexOf("?");
    if (value_68 >= 0) value_67 = req_23.originalUrl.slice(value_68 + 1);
    logger.info("QUERY_STRING=" + value_67);
    child_process.execAsync("./appstore.cgi", {
      cwd: "/mnt/internal/www/cgi",
      env: {
        QUERY_STRING: value_67
      }
    }).then(function (arg1_31) {
      logger.info(arg1_31);
      var value_69 = arg1_31.split("\n");
      var value_70 = "text/html";
      while (value_69.length) {
        var value_71 = value_69[0].match(/^Content-Type:\s*(\S+?)\r/i);
        if (value_71) {
          value_70 = value_71[1];
          logger.info("Found Content-Type of " + value_70);
          value_69.shift();
          value_69.shift();
        } else {
          break;
        }
      }
      res_20.setHeader("Content-Type", value_70);
      res_20.send(value_69.join("\n"));
    });
  });
  function helper_6(arg1_32, arg2_10) {
    if (arg2_10.tid) clearTimeout(arg2_10.tid);
    arg2_10.tid = null;
    try {
      var value_72 = fs.openSync(arg1_32, "r");
      var value_73 = fs.fstatSync(value_72);
      if (value_72) {
        fs.closeSync(parseInt(value_72));
      }
      if (value_73.ino && value_73.ino != arg2_10.inode) {
        if (arg2_10.tail && arg2_10.tail.kill) arg2_10.tail.kill();
        arg2_10.tail = child_process.spawn("tail", ["-c" + arg2_10.prevBytes, "-f", arg1_32]);
        if (arg2_10.callback && typeof arg2_10.callback == "function") arg2_10.tail.stdout.on("data", arg2_10.callback);
      }
      arg2_10.fd = value_72;
      arg2_10.inode = value_73.ino;
    } catch (error_10) {
      logger.warn("checkFile ", arg1_32, error_10.message);
      if (arg2_10.tail) {
        if (arg2_10.tail.kill) arg2_10.tail.kill();
        delete arg2_10.tail;
      }
    }
    if (arg2_10.tid == null) {
      arg2_10.tid = setTimeout(function () {
        helper_6(arg1_32, arg2_10);
      }, 5000);
    }
  }
  router.get("/api/v1/logs/(.*)", rh.requireAuth("/sysman-readonly"), function (req_24, res_21) {
    var value_74 = req_24.path.substring(("/api/v1/logs/").length);
    if (_.endsWith(value_74, "/html")) {
      res_21.locals.query = req_24.query;
      res_21.locals.logname = value_74.substring(0, value_74.length - 5);
      res_21.render("logs", {
        title: "logs",
        open: "<*",
        close: "*>"
      });
      return;
    }
    var value_75 = "/var/log/" + value_74;
    if (!fs.existsSync(value_75)) {
      res_21.status(404).send({
        error: value_75 + " does not exist."
      });
      return;
    }
    var PREVBYTES_2 = req_24.query.PREVBYTES;
    if (!PREVBYTES_2) PREVBYTES_2 = "500000";
    var value_76 = {
      prevBytes: PREVBYTES_2
    };
    var value_77 = null;
    var SUBSCRIPTIONCLIENT_3 = req_24.query.SUBSCRIPTIONCLIENT;
    if (SUBSCRIPTIONCLIENT_3) {
      value_77 = ev.addSubscription({
        route: req_24.baseUrl + req_24.path,
        url: req_24.originalUrl
      });
      var subscriptionId_3 = value_77.initSubscription(req_24);
      var items_2 = [];
      var value_78 = _.throttle(function () {
        if (items_2.length > 0) {
          var items_2_2 = items_2;
          items_2 = [];
          value_77.emitToClient(items_2_2);
        }
      }, 200, {
        leading: true,
        trailing: true
      });
      value_77.on("end", function () {
        if (value_76) {
          if (value_76.tid) {
            clearTimeout(value_76.tid);
            value_76.tid = null;
          }
          if (value_76.tail) value_76.tail.kill();
        }
      });
      value_77.on("start", function () {
        value_76.callback = function (arg1_33) {
          items_2.push(arg1_33.toString("utf8"));
          value_78();
        };
        var value_83 = "tail -c " + value_76.prevBytes + " -F " + value_75;
        if (process.platform == "darwin") value_83 = "ssh root@" + config.get("ip") + " \"" + value_83 + "\"";
        value_76.tail = child_process.spawn(value_83, [], {
          shell: true
        });
        if (value_76.callback && typeof value_76.callback == "function") {
          value_76.tail.stdout.on("data", value_76.callback);
          value_76.tail.stderr.on("data", value_76.callback);
        }
      });
      value_77.init(SUBSCRIPTIONCLIENT_3);
      res_21.send({
        subscriptionId: subscriptionId_3
      });
    } else {
      if (req_24.query.IP) {
        if (!require("net").isIP(req_24.query.IP)) {
          res_21.status(400).send({
            error: "Not a valid IP address: " + req_24.query.IP
          });
          return;
        }
        var items_3 = [];
        var value_79 = Path.dirname(value_74).split("/");
        if (value_79) {
          for (var value_80 = 0; value_80 < value_79.length; value_80++) {
            items_3.push("cd " + value_79[value_80]);
          }
        }
        var value_81 = Path.join(os.tmpdir(), crypto.randomBytes(Math.ceil(4)).toString("hex") + Path.basename(value_74));
        items_3.push("get " + Path.basename(value_74) + " " + value_81);
        var value_82 = "'\\\\" + req_24.query.IP + "\\log' -c '" + items_3.join(";") + "'";
        smbclient.executeSmbclientCmd(value_82, "guest", undefined, undefined, os.tmpdir()).then(function (arg1_34, arg2_11) {
          res_21.sendFile(value_81);
        }).delay(60000).then(function () {
          return fs.unlinkAsync(value_81);
        }).catch(function (error_11) {
          res_21.status(400).send({
            error: error_11.message
          });
        });
      } else {
        res_21.sendFile(value_75);
      }
    }
  });
  router.get("/api/v1/logs/:logname/html", rh.requireAuth("/director-readonly"), function (req_25, res_22) {});
  router.get("/api/v1/mux", rh.requireAuth("/director-readonly"), function (req_26, res_23) {
    res_23.locals.query = req_26.query;
    res_23.locals.logname = req_26.params.logname;
    res_23.render("mux", {
      title: "mux",
      open: "<*",
      close: "*>"
    });
  });
  router.get("/brokerversion", function (req_27, res_24) {
    res_24.send({
      "Control4 Broker Version": brokerVersion
    });
  });
  router.get("/api/v1/ps", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_28, res_25) {
    var q_2 = req_28.locals.q;
    var fl_2 = req_28.locals.fl;
    var value_84 = "psreal aux";
    if (process.platform == "darwin") value_84 = "ps au";
    child_process.exec(value_84, function (arg1_35, arg2_12, arg3_5) {
      var value_85 = arg2_12.split(/\n/);
      var items_4 = [];
      _.each(value_85, function (arg1_36) {
        var value_87 = (/(.+?)\s+(.+?)\s+(.+?)\s+(.+?)\s+(.+?)\s+(.+?)\s+(.+?)\s+(.+?)\s+(.+?)\s+(.+?)\s+(.+?)$/).exec(arg1_36);
        if (value_87) {
          value_87.splice(0, 1);
          var value_88 = {};
          value_88.cmd = value_87[10];
          value_88.user = value_87[0];
          value_88.pid = value_87[1];
          value_88.cpu = value_87[2];
          value_88.vsz = value_87[4];
          value_88.rss = value_87[5];
          items_4.push(value_88);
        }
      });
      var value_86;
      if (q_2 != "") value_86 = sift(q_2, items_4);
      if (!value_86 || value_86.length == 0) value_86 = items_4;
      var value_86_2 = value_86;
      if (fl_2 && Array.isArray(fl_2) && fl_2.length > 0) value_86_2 = rh.filterItems(value_86, fl_2, false);
      res_25.send(value_86_2);
    });
  });
  router.get("/favicon.ico", function (req_29, res_26) {
    logger.info("favicon.ico requested.  returning 404");
    res_26.status(404).send("");
  });
  router.get("/api/v1/common_name", function (req_30, res_27) {
    res_27.send({
      commonName: config.get("systemCommonName")
    });
  });
  router.get("/api/v1/subscriptions", rh.requireAuth("/director-readonly"), function (req_31, res_28) {
    var subscriptions = ev.getSubscriptions();
    var items_5 = [];
    _.each(subscriptions, function (arg1_37) {
      items_5.push({
        clientId: arg1_37.clientId,
        subscriptionEvents: arg1_37.subscriptionEvents,
        eventCount: arg1_37.eventCount,
        subscriptionDuration: Math.round((new Date().getTime() - arg1_37.startTime.getTime()) / 1000),
        clientIP: arg1_37.clientIP,
        subscriptionId: arg1_37.subscriptionId,
        route: arg1_37.route,
        url: arg1_37.url
      });
    });
    res_28.send(items_5);
  });
  exports.check405 = function (arg1_38, arg2_13, arg3_6) {
    if (!arg1_38.locals) arg1_38.locals = {};
    arg1_38.locals.check405 = true;
    var keys_2 = Object.keys(arg1_38.route.methods);
    arg1_38.locals.route = arg1_38.route;
    keys_2 = _.reject(keys_2, function (arg1_39) {
      return arg1_39[0] == "_";
    });
    if (arg1_38.locals.methods) arg1_38.locals.methods.concat(keys_2); else arg1_38.locals.methods = keys_2;
    arg3_6();
  };
  exports.send405 = function (arg1_40, arg2_14, arg3_7) {
    if (arg1_40.locals && arg1_40.locals.check405) {
      arg2_14.status(405).set("Allow", arg1_40.locals.methods.join(", ").toUpperCase()).send();
    } else arg3_7();
  };
  var value_36;
  exports.traverseRoutes = value_36 = function (arg1_41, arg2_15) {
    var items_6 = [];
    arg2_15 = arg2_15 || "";
    if (typeof arg1_41.stack == "undefined") return;
    var stack_2 = arg1_41.stack;
    _.each(stack_2, function (arg1_42) {
      if (arg1_42.name == "router") {
        let value_90 = "";
        const value_91 = arg1_42.regexp.toString().match(/\/\^(.*)\(\?\:.*/);
        if (Array.isArray(value_91) && value_91[1]) {
          value_90 = value_91[1].replace(/\\/g, "");
        }
        value_90 += "/";
        const value_92 = (arg2_15 + value_90).replace(/\/\//g, "/");
        items_6 = items_6.concat(value_36(arg1_42.handle, value_92));
      }
      if (arg1_42.name == "handle") {
        var value_89 = Object.keys(arg1_42.route.methods).join(",");
        let value_93 = (arg2_15 + arg1_42.route.path).replace(/\/\//g, "/");
        items_6.push({
          method: value_89,
          route: value_93
        });
      }
    });
    return items_6;
  };
  exports.traverseRoutes405 = function (arg1_43) {
    if (typeof arg1_43.stack == "undefined") return;
    _.each(arg1_43.stack, function (arg1_44) {
      if (arg1_44.name == "router") {
        exports.traverseRoutes405(arg1_44.handle);
      } else if (arg1_44.route) {
        var route_2 = arg1_44.route;
        if (route_2.path !== "(.*)") {
          if (!route_2.methods._all) {
            route_2.all(exports.check405);
          }
        }
      }
    });
  };
  router.get("/api/v1/routes", function (req_32, res_29) {
    var value_94 = value_36(app.router);
    res_29.send(value_94);
  });
  router.get("/api/v1/routes/html", function (req_33, res_30) {
    res_30.locals.query = req_33.query;
    res_30.render("routes", {
      title: "routes",
      open: "<*",
      close: "*>"
    });
  });
  router.get("/api/v1/heapdump", function (req_34, res_31) {
    var heapdump = require("heapdump");
    heapdump.writeSnapshot(function (arg1_45, arg2_16) {
      logger.info("Heap dumped to", arg2_16);
      res_31.send({
        status: "Heap dumped to " + arg2_16
      });
    });
  });
  router.get("/api/v1/developerMode", function (req_35, res_32) {
    checkJwt(wsConvenience.developerModeToken, function (arg1_46, arg2_17) {
      if (!arg1_46) {
        wsConvenience.developerModeToken = null;
      }
      res_32.send({
        developerMode: wsConvenience.developerModeToken != null
      });
    });
  });
  var memoryTracker = require("./memoryTracker.js");
  router.use("/api/v1", memoryTracker.init());
  wsConvenience = require("./wsConvenience.js");
  router.use("", wsConvenience.init());
  var bonjourConvenience = require("./bonjourConvenience.js");
  router.use("", bonjourConvenience.init());
  router.post("/api/v1/password", rh.requireAuth("/director"), function (req_36, res_33) {
    var newPassword_2 = req_36.body.newPassword;
    var oldPassword_2 = req_36.body.oldPassword;
    if (!newPassword_2) {
      res_33.status(400).send({
        error: "Must specify a new password."
      });
    }
    if (!oldPassword_2) {
      oldPassword_2 = "t0talc0ntr0l4!";
    }
    if (typeof newPassword_2 == "undefined" || newPassword_2 == "") {
      res_33.status(400).send({
        error: "Please provide newPassword."
      });
      return;
    }
    if (typeof oldPassword_2 == "undefined" || oldPassword_2 == "") {
      res_33.status(400).send({
        error: "Please provide oldPassword."
      });
      return;
    }
    var value_95 = ("passwd \"root\" \"{0}\" \"{1}\"").format(oldPassword_2, newPassword_2);
    sysman.Request({
      command: value_95,
      closeOnCallback: true,
      timeout: 5000
    }, function (arg1_47, arg2_18) {
      logger.info(arg2_18);
      if (arg2_18 == "") res_33.send({
        result: "Success"
      }); else res_33.status(401).send({
        error: arg2_18
      });
    });
  });
}
function isDirectorEnabled() {
  return fs.readFileAsync("/etc/sysman.d/director", "utf8").then(function (arg1_48) {
    var daemon_2 = rh.parseXML(arg1_48).daemon;
    return daemon_2.enabled == 1;
  }).catch(function (error_12) {
    return true;
  });
}
function restartIfDirectorEnabledChanged(arg1_49) {
  fs.statAsync("/etc/sysman.d/director").then(function (arg1_50) {
    if (arg1_50.mtime.getTime() != arg1_49.mtime.getTime()) {
      logger.info("Director sysman file time changed, checking to see if director is enabled");
      return isDirectorEnabled().then(function (arg1_51) {
        if (arg1_51 != director.isInitialized) {
          logger.warn("Broker will restart in the proper mode, exiting.");
          process.exit();
        }
      });
    }
  });
}
var watcherBackupTimerId = null;
function startDirectorEnabledCheck() {
  fs.statAsync("/etc/sysman.d/director").then(function (arg1_52) {
    var value_96 = fs.watch("/etc/sysman.d/director");
    value_96.on("change", function (arg1_53, arg2_19) {
      logger.info("Director enabled watcher event " + arg1_53 + " for file " + arg2_19);
      restartIfDirectorEnabledChanged(arg1_52);
    });
    value_96.on("error", function (arg1_54) {
      logger.info("Director enabled watcher error " + JSON.stringify(arg1_54));
      throw arg1_54;
    });
    if (watcherBackupTimerId) clearInterval(watcherBackupTimerId);
    watcherBackupTimerId = setInterval(function () {
      logger.debug("Checking to see if director sysman file time has changed");
      restartIfDirectorEnabledChanged(arg1_52);
    }, 60000);
    return isDirectorEnabled().then(function (arg1_55) {
      if (arg1_55 != director.isInitialized) {
        logger.warn("Director started after we last checked.  Broker will restart in the proper mode, exiting.");
        process.exit();
      }
    });
  }).catch(function (error_13) {
    logger.error("Error initializing director watcher! Error was " + error_13.message);
  });
}
function attemptDefaultAuthentication() {
  logger.warn("Begin Attempt Default Authentication");
  return new Promise(function (resolve_4, reject_4) {
    var value_97 = "";
    director.authenticate("", value_97, function (arg1_56) {
      if (arg1_56 && arg1_56.status == "success") {
        logger.info("director successfully authenticated");
        resolve_4();
      } else {
        logger.warn("director authenticate:" + JSON.stringify(arg1_56));
        reject_4(new Error(arg1_56.reason));
      }
    });
  });
}
function setupSoapQueue() {
  if (director && director.removeListener) {
    director.removeListener("bDirectorStatus", onDirectorStatusChanged);
    director.removeListener("bDirectorAuthenticated", onDirectorAuthenticated);
  }
  director.on("bDirectorStatus", onDirectorStatusChanged);
  director.on("bDirectorAuthenticated", onDirectorAuthenticated);
}
function onDirectorStatusChanged(arg1_57) {
  var value_98 = 0;
  var callback_3 = function (arg1_58) {
    logger.warn("Starting tryauth with ", arg1_58, " timeout");
    setTimeout(function () {
      attemptDefaultAuthentication().catch(function (error_14) {
        logger.error("Attempted to authenticate but received an error: ", error_14.message);
        callback_3(10000);
        value_98++;
        if (value_98 == 5) {
          logger.error("Attempted to authenticate too many times.  Exiting.");
          process.exit();
        }
        logger.warn("Trying again in 10 seconds.");
      });
    }, arg1_58);
  };
  if (arg1_57 == "disconnected") {
    if (ph.resetCache) ph.resetCache();
    callback_3(10000);
  }
}
function onDirectorAuthenticated(arg1_59) {
  logger.info("SOAP STREAM AUTHENTICATED: ", arg1_59);
  if (arg1_59 == true) {
    let value_99 = -1;
    return director.getInitialProjectVersion().then(function (value_99Arg) {
      value_99 = value_99Arg;
    }).then(function () {
      return director.initialParseProject();
    }).then(function () {
      director.enableEvents(clientConnected);
    }).then(function () {
      if (director.ProjectVersion != value_99) {
        logger.warn("Project version changed while parsing project.  Restarting.");
        process.exit();
      }
    }).then(function () {
      return director.reloadAllProjectVariables();
    }).then(function () {
      return setupRoutes();
    }).then(function () {
      if (!measuredStartup) {
        measuredStartup = true;
        performance.mark("startup-end");
        performance.measure("startup", "startup-begin", "startup-end");
        performance.clearMarks("startup-begin");
        performance.clearMarks("startup-end");
      }
    }).catch(function (error_15) {
      logger.error("Caught an error initializing broker: ", error_15.message, error_15.stack);
      process.exit();
    });
  }
}
function setupDirectorRoutes() {
  const callback_4 = async arg1_60 => {
    const value_100 = {
      driver: "",
      controllerDriverExists: false,
      zserverEnabledEx: "",
      zapStatusEx: "",
      zserverUserStateEx: "",
      isIdentified: false,
      zapIsCoordinator: false,
      meshStatus: "0",
      directorUUID: undefined,
      directorName: undefined
    };
    const callback_5 = async () => {
      try {
        const value_101 = await director.sendCommandPromise("GetZservers", {}, false);
        const value_102 = rh.parseXML(value_101);
        if (value_102 && value_102.c4soap && value_102.c4soap.zservers && value_102.c4soap.zservers.deviceid) {
          let deviceid_2 = value_102.c4soap.zservers.deviceid;
          if (!Array.isArray(deviceid_2)) {
            deviceid_2 = [deviceid_2];
          }
          director.DeviceZServersTable = deviceid_2;
          logger.debug("zservers: ", deviceid_2);
        } else {
          director.DeviceZServersTable = [];
          logger.debug("no zservers.");
        }
      } catch (error_16) {
        logger.warn("Error getting ZServers", error_16);
      }
    };
    const callback_6 = async () => {
      try {
        await director.updateDirectorInfo();
        value_100.directorUUID = director.directorUuid;
        value_100.directorName = director.directorName;
        value_100.directorDeviceId = director.directorId;
      } catch (error_17) {
        logger.warn("Error updating director info", error_17);
      }
    };
    const callback_7 = async () => {
      try {
        const value_103 = await director.sendCommandPromise("GetVersionInfo", {}, false);
        const value_104 = rh.parseXML(value_103);
        if (value_104 && value_104.c4soap && value_104.c4soap.versions && value_104.c4soap.versions.version) {
          value_100.versions = value_104.c4soap.versions.version;
        } else {
          throw {
            message: "Error geting version info",
            jsOut: value_104
          };
        }
      } catch (error_18) {
        logger.error(error_18);
        throw error_18;
      }
    };
    const callback_8 = async () => {
      try {
        if (value_100.directorDeviceId) {
          const value_105 = await director.sendDeviceCommandPromise(value_100.directorDeviceId, "GET_IS_IDENTIFIED", {});
          const value_106 = rh.parser.toJson(value_105, {
            sanitize: false,
            object: true
          });
          logger.debug("is identified:", JSON.stringify(value_106));
          if (value_106.c4soap.network_status) {
            value_100.isIdentified = value_106.c4soap.network_status.identified;
          } else value_100.isIdentified = false;
        }
      } catch (error_19) {
        logger.warn("Error getting is identified", error_19);
      }
    };
    const callback_9 = async () => {
      try {
        const value_107 = await zigbeeConvenience.getAllZigbeeDevStatus(arg1_60, director.DeviceZServersTable, true);
        _.each(value_107, arg1_61 => {
          _.each(arg1_61, (arg1_62, arg2_20) => {
            if (arg2_20 != "id") {
              value_100[arg2_20] = arg1_62;
            }
          });
        });
      } catch (error_20) {
        logger.warn("Error getting zigbee dev status", error_20);
      }
    };
    try {
      await callback_5();
      await callback_6();
      await callback_7();
      await callback_8();
      await callback_9();
      value_100.driver = config.get("primaryControllerDriver");
      value_100.controllerDriverExists = director.Items.projectItems.find({
        filename: value_100.driver
      }).length > 0;
      value_100.directorIP = config.get("currentDirectorIP");
      value_100.directorMAC = config.get("systemMacAddress");
      value_100.zservers = director.DeviceZServersTable;
      value_100.directorCommonName = config.get("systemCommonName");
      value_100.swVersions = {
        brokerVersion: brokerVersion,
        brokerVersionDate: brokerVersionDate
      };
      return value_100;
    } catch (error_21) {
      logger.error("Error getPlatformStatus: ", error_21);
      throw error_21;
    }
  };
  router.get("/api/v1/platform_status", async (req_37, res_34) => {
    const value_108 = {};
    if (req_37.query.MESH) {
      value_108.mesh = rh.stringToBoolean(req_37.query.MESH);
    }
    if (req_37.query.ZSERVER) {
      value_108.zserver = rh.stringToBoolean(req_37.query.ZSERVER);
    }
    if (req_37.query.ZAPS) {
      value_108.zaps = rh.stringToBoolean(req_37.query.ZAPS);
    }
    if (req_37.query.ZNODES) {
      value_108.znodes = rh.stringToBoolean(req_37.query.ZNODES);
    }
    if (req_37.query.ALLZIGBEE) {
      value_108.allzigbee = rh.stringToBoolean(req_37.query.ALLZIGBEE);
    }
    try {
      const value_109 = await callback_4(value_108);
      return res_34.send(value_109);
    } catch (error_22) {
      return res_34.status(400).send(error_22);
    }
  });
  router.use(function (arg1_63, arg2_21, arg3_8) {
    requestQueue.push({
      req: arg1_63,
      res: arg2_21,
      next: arg3_8
    });
  });
  router.get("/api/v1/login", rh.requireAuth("/director-readonly"), function (req_38, res_35) {
    var PASSWORD_2 = req_38.query.PASSWORD;
    var USERNAME_2 = req_38.query.USERNAME;
    if (director.Password == PASSWORD_2) {
      res_35.send({
        result: "Same password.  Nothing to do."
      });
      return;
    }
    if (typeof PASSWORD_2 == "undefined" || PASSWORD_2 == "") {
      res_35.status(400).send({
        error: "Please provide password."
      });
      return;
    }
    director.authenticate(USERNAME_2, PASSWORD_2, function (arg1_64) {
      res_35.send({
        result: arg1_64
      });
      logger.info("ReInitializing with new authentication information.");
    });
  });
  var updateAgent = require("./updateAgent.js");
  router.use("/api/v1/agents/update_manager", updateAgent.init());
  var zigbeeConvenience = require("./zigbeeConvenience.js");
  router.use("", zigbeeConvenience.init());
  var zwaveConvenience = require("./zwaveConvenience.js");
  router.use("", zwaveConvenience.init());
  director.once("bDirectorAuthenticated", function (arg1_65) {
    stats.increment("bDirectorAuthenticated");
    logger.info("Director Authenticated - setting up director events");
    setupDirectorEvents();
  });
}
function setupDirectorEvents() {
  logger.info("Setting up director events.");
  var value_110 = "Unknown";
  director.on("OnZigbeeMeshChanged", function (arg1_66) {
    arg1_66.mesh = rh.parseXMLinJSON(JSON.parse(JSON.stringify(arg1_66))).mesh;
    if (arg1_66.mesh && arg1_66.mesh.mesh_info) {
      var status__2 = arg1_66.mesh.mesh_info.status_;
      if (status__2 != value_110) {
        logger.info("Zigbee Mesh status changed from ", value_110, " to ", status__2);
      }
      value_110 = status__2;
    }
  });
  director.on("OnZigbeeNodesChanged", function (arg1_67) {
    director.processZigbeeEvents(arg1_67, function (arg1_68) {
      console.log("Updated zigbee nodes");
    });
  });
  director.on("OnItemMoved", function (arg1_69) {
    director.onItemChanged(arg1_69);
  });
  director.on("OnItemAdded", function (arg1_70) {
    director.onItemAdded(arg1_70);
  });
  director.on("OnItemNameChanged", function (arg1_71) {
    director.onItemChanged(arg1_71);
  });
  director.on("OnBindingEntryAdded", function (arg1_72) {
    director.onItemChanged(arg1_72);
  });
  director.on("OnBindingEntryRemoved", function (arg1_73) {
    director.onItemChanged(arg1_73);
  });
  director.on("OnBindingEntryRenamed", function (arg1_74) {
    director.onItemChanged(arg1_74);
  });
  director.on("OnNetworkBindingAdded", function (arg1_75) {
    director.onItemChanged(arg1_75);
  });
  director.on("OnNetworkBindingRemoved", function (arg1_76) {
    director.onItemChanged(arg1_76);
  });
  director.on("OnNetworkBindingStatusChanged", function (arg1_77) {
    director.onItemChanged(arg1_77);
  });
  director.on("OnNetworkBindingAddressChanged", function (arg1_78) {
    director.onItemChanged(arg1_78);
  });
  director.on("OnNetworkBindingRegistered", function (arg1_79) {
    director.onItemChanged(arg1_79);
  });
  director.on("OnDeviceDataChanged", function (arg1_80) {
    director.onItemChanged(arg1_80);
  });
  director.on("OnItemDataChanged", function (arg1_81) {
    director.onItemChanged(arg1_81);
  });
  director.on("OnItemRemoved", function (arg1_82) {
    director.removeItem(arg1_82);
  });
  director.on("OnDeviceIdentified", function (arg1_83) {});
  director.on("OnSystemShutDown", function () {
    stats.increment("system_shutdown");
  });
  director.onDataToUI(100116, function (arg1_84) {
    if (arg1_84.iddevice == 100116 && arg1_84.data.updateagent.status == "device_status" && arg1_84.data.updateagent.deviceid == director.directorId && arg1_84.data.updateagent.devicestate == "Complete") {
      try {
        var value_111 = getBrokerVersion();
        if (value_111 && value_111 != brokerVersion) {
          logger.warn("Broker version " + value_111 + " is different than the startup Broker version " + brokerVersion + ". Restarting broker...");
          process.exit();
        }
      } catch (error_23) {}
    }
  });
  director.on("OnSysmanResponse", function (arg1_85) {
    if (arg1_85.response.match(/abled zserver2/)) {
      director.updateZigbeeZservers();
    }
  });
  director.on("OnSysmanResponse", function (arg1_86) {
    if (arg1_86.response.match(/abled zap/)) {
      director.updateZigbeeZservers();
    }
  });
  director.on("bOnItemAdded", function (arg1_87) {
    ev.processRaw("bOnItemAdded", arg1_87);
  });
  director.on("bCodeItemsUpdated", function (arg1_88) {
    ev.processRaw("bCodeItemsUpdated", arg1_88);
  });
  director.on("bVariableAdded", function (arg1_89) {
    ev.processRaw("bVariableAdded", arg1_89);
  });
  director.on("bVariableRemoved", function (arg1_90) {
    ev.processRaw("bVariableRemoved", arg1_90);
  });
  director.on("bVariableRenamed", function (arg1_91) {
    ev.processRaw("bVariableRenamed", arg1_91);
  });
  director.on("bLocaleChanged", function (arg1_92) {
    ev.processRaw("bLocaleChanged", arg1_92);
  });
  director.on("bProjectParsedByBroker", function (arg1_93) {
    stats.increment("bProjectParsedByBroker");
    ev.processRaw("bProjectParsedByBroker", arg1_93);
  });
  director.on("bItemOnlineStatusChanged", function (arg1_94) {
    stats.increment("bItemOnlineStatusChanged");
    ev.processRaw("bItemOnlineStatusChanged", arg1_94);
  });
  director.on("bProjectLoaded", function (arg1_95) {
    stats.increment("bProjectLoaded");
    ev.processRaw("bProjectLoaded", arg1_95);
  });
  director.on("bProjectVersionChanged", function (arg1_96) {
    ev.processRaw("bProjectVersionChanged", arg1_96);
  });
  director.on("bNetworkConnectionsChanged", function (arg1_97) {
    ev.processRaw("bNetworkConnectionsChanged", arg1_97);
  });
  director.on("bNetworkBindingsChanged", function (arg1_98) {
    ev.processRaw("bNetworkBindingsChanged", arg1_98);
  });
  director.on("bZigbeeNodesChanged", function (arg1_99) {
    ev.processRaw("bZigbeeNodesChanged", arg1_99);
  });
  director.on("bZigbeeGotAllNodes", function (arg1_100) {
    ev.processRaw("bZigbeeGotAllNodes", arg1_100);
  });
  director.on("bZigbeeZserversUpdated", function (arg1_101) {
    ev.processRaw("bZigbeeZserversUpdated", arg1_101);
  });
  director.on("bDirectorStatus", function (arg1_102) {
    ev.processRaw("bDirectorStatus", arg1_102);
  });
  director.on("bProgrammingCached", function (arg1_103) {
    ev.processRaw("bProgrammingCached", arg1_103);
  });
  director.on("OnAlive", function (arg1_104) {
    director.changeDirectorStatus(director.DirectorStatus, true);
  });
  status.on("bStatus", function (arg1_105) {
    ev.processRaw("bStatus", arg1_105);
  });
  director.on("SystemEvent", function (arg1_106) {
    if (arg1_106.evtName == "OnAlive" && arg1_106.status == "Idle" || arg1_106.evtName == "OnProjectChanged") {} else if (config.get("systemevents")) logger.verbose(JSON.stringify(arg1_106));
  });
}
function initializeRequestQueue() {
  var value_112 = config.get("directorContactTimeout");
  requestQueue = async.queue(function (arg1_107, arg2_22) {
    logger.debug("queue processing request:", arg1_107.req.method, arg1_107.req.originalUrl.substr(0, 160), arg1_107.req.originalUrl.length > 160 ? "..." : "", JSON.stringify(arg1_107.req.body).substr(0, 80), arg1_107.req.body.length > 80 ? "..." : "");
    arg1_107.req.startProcessing = Date.now();
    if (director.isInitialized && director.DirectorStatus != "connected" && director.DirectorStatus != "locked") {
      if (!disconnectedSince) disconnectedSince = Date.now();
      var value_113 = (Date.now() - disconnectedSince) / 1000;
      if (value_113 > value_112) {
        logger.error("Unable to contact director for last " + value_113 + " seconds.  Discarding ", requestQueue.length(), "requests.");
        arg1_107.res.status(503).send({
          error: "Director is " + director.DirectorStatus
        });
        arg2_22();
        return;
      }
      logger.info("Director status: ", director.DirectorStatus);
      setTimeout(function () {
        requestQueue.unshift(arg1_107);
        arg2_22();
      }, 3000);
      return;
    } else {
      disconnectedSince = null;
    }
    arg1_107.next();
    arg2_22();
  });
}
function reinitializeBroker() {
  if (director.isInitialized) director.disconnect();
  for (var value_114 = 0; value_114 < httpSockets.length; value_114++) {
    logger.info("socket #" + value_114 + " destroyed");
    httpSockets[value_114].destroy();
  }
  httpServer.close(function (arg1_108) {
    if (arg1_108) throw arg1_108;
    startBroker();
  });
}
function startBroker() {
  if (process.platform == "darwin") {
    Promise.longStackTraces();
  }
  brokerVersion = getBrokerVersion();
  brokerVersionDate = getBrokerVersionDate();
  logger.warn("Broker version is", brokerVersion, brokerVersionDate);
  logger.info("Broker PID is " + process.pid);
  if (config.get("tlsBufferSize")) {
    tls.SLAB_BUFFER_SIZE = config.get("tlsBufferSize");
  } else {
    tls.SLAB_BUFFER_SIZE = 128 * 1024;
  }
  initializeRequestQueue();
  reniceBroker().then(function () {
    logger.info("Setting up process handlers");
    return setupProcessHandlers();
  }).then(function () {
    logger.info("Initializing broker");
    return initializeBroker();
  }).then(function () {
    return isDirectorEnabled();
  }).then(function (arg1_109) {
    logger.info("Director enabled:", arg1_109, ", running in", arg1_109 ? "normal mode" : "reduced mode");
    startDirectorEnabledCheck();
    status = require("./status");
    router.use("/api/v1/status", status.init());
    if (arg1_109) {
      driverWatcher = require("./driverWatcher.js");
      router.use("/api/v1/drivers/files", driverWatcher.init());
      director.init();
      setupDirectorRoutes();
      logger.info("Initializing director connection");
      setupSoapQueue();
      return attemptDefaultAuthentication();
    } else {
      director.changeDirectorStatus("disabled");
    }
  }).catch(function (error_24) {
    console.log("Error starting broker.  This usually happens because director can not be reached or has become unresponsive.  Please check director logs for activity or check file handles for available sockets.  To enable broker and director a chance to fully recover, broker will now exit and wait for system manager to restart the broker process.");
    if (error_24.stack) {
      console.log(error_24.stack);
      if (error_24.parent && error_24.parent.stack) {
        console.log("Nested inner stack:");
        console.log(error_24.parent.stack);
      }
    } else {
      console.log("Error text: " + error_24.toString());
    }
    process.exit();
  });
}
const perfObserver = new PerformanceObserver(arg1_110 => {
  const value_115 = arg1_110.getEntries()[0];
  stats.timing(value_115.name, value_115.duration);
  logger.info("Time for ('" + value_115.name + "')", value_115.duration);
});
perfObserver.observe({
  entryTypes: ["measure"],
  buffered: false
});
startBroker();
