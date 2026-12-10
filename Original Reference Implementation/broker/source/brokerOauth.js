// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var Promise = require("bluebird");
var fs = Promise.promisifyAll(require("fs-extra"));
var request = Promise.promisifyAll(require("request"));
var Path = require("path");
var soap = require("soap");
var url = require("url");
var config = require("./config");
var logger = require("./logger");
var rh = require("./routeHelper.js");
var stats = require("./stats");
var director;
var router = require("express").Router();
var child_process = Promise.promisifyAll(require("child_process"));
var NodeCache = require("node-cache");
var certFileString;
var caFileString;
var certsLoadedPromise;
var tokenCache = new NodeCache();
var versionsAvailable = {};
tokenCache.on("expired", function (arg1) {
  logger.info("expired ", arg1, " from token cache");
});
exports.init = function () {
  director = require("./director");
  director.onDataToUI(100117, function (arg1_2) {
    if (arg1_2.iddevice != 100117) return;
    if (arg1_2.data) {
      if (arg1_2.data.GetState) {
        if (arg1_2.data.GetState.Status == "Credentials revoked.") {
          logger.info("Controller unregistered.  Discarding oauth token and controller cert.");
          reset();
        }
      }
    }
  });
  return router;
};
function reset() {
  certsLoadedPromise = null;
  tokenCache.del("token");
}
function loadCerts() {
  if (!certsLoadedPromise) {
    var value = config.get("client_cert_file");
    var value_2 = config.get("cacert");
    if (process.platform == "darwin") {
      certsLoadedPromise = child_process.execAsync("ssh root@" + config.get("ip") + " \"cat " + value + "\"").then(function (arg1_3) {
        certFileString = Buffer.from(arg1_3, "utf8");
        if (certFileString.indexOf("-----BEGIN PRIVATE KEY-----") == -1) {
          reset();
          return Promise.reject("Unable to load certificate.");
        }
        return child_process.execAsync("ssh root@" + config.get("ip") + " \"cat " + value_2 + "\"");
      }).then(function (arg1_4) {
        caFileString = Buffer.from(arg1_4, "utf8");
        if (caFileString.indexOf("-----BEGIN CERTIFICATE-----") == -1) {
          reset();
          return Promise.reject("Unable to load cacert.");
        }
      });
    } else {
      certFileString = fs.readFileSync(config.get("client_cert_file"));
      caFileString = fs.readFileSync(config.get("cacert"));
      if (caFileString.indexOf("-----BEGIN CERTIFICATE-----") == -1) {
        reset();
        return Promise.reject("Unable to load cacert.");
      }
      if (certFileString.indexOf("-----BEGIN PRIVATE KEY-----") == -1) {
        reset();
        return Promise.reject("Unable to load certificate.");
      }
      certsLoadedPromise = Promise.resolve();
    }
  }
  return certsLoadedPromise;
}
const BROKER_APP_KEY = "18ecf14812e04e4b8a9826daf870bcd745167aa9";
const app_key = BROKER_APP_KEY;
function getLocator(arg1_5, arg2) {
  return new Promise(function (resolve_2, reject_2) {
    var value_3 = {
      _xml: "\n         <ns1:locate>\n\t\t\t<identificationParameters>\n\t\t\t\t<parameter>\n\t\t\t\t\t<key>servicename</key>\n\t\t\t\t\t<value>" + arg1_5 + "</value>\n\t\t\t\t</parameter>\n\t\t\t\t<parameter>\n\t\t\t\t\t<key>commonname</key>\n\t\t\t\t\t<value>" + arg2 + "</value>\n\t\t\t\t</parameter>\n\t\t\t</identificationParameters>\n\t\t</ns1:locate>"
    };
    var value_4 = config.get("locator.service_url");
    soap.createClientAsync(value_4 + "?wsdl", {
      envelopeKey: "SOAP-ENV",
      wsdl_options: {
        key: certFileString,
        cert: certFileString,
        ca: [caFileString]
      }
    }).then(arg1_6 => {
      return arg1_6.locateAsync(value_3).then(arg1_7 => {
        if (Array.isArray(arg1_7) && arg1_7[0].return && arg1_7[0].return.endPointURL) resolve_2(arg1_7[0].return.endPointURL); else reject_2(new Error("Bad output from locator: " + arg1_7[1]));
      }).catch(error_2 => {
        reject_2(error_2);
      });
    });
  }).timeout(15000);
}
function getToken(arg1_8, arg2_2, arg3) {
  return getLocator("AUTHENTICATION", arg1_8).then(arg1_9 => {
    return new Promise(function (resolve_3, reject_3) {
      soap.createClientAsync(arg1_9 + "/v1/soap?wsdl", {
        envelopeKey: "SOAP-ENV",
        wsdl_options: {
          key: arg2_2,
          cert: arg2_2,
          ca: [arg3]
        }
      }).then(arg1_10 => {
        arg1_10.setSecurity(new soap.ClientSSLSecurity(arg2_2, arg2_2, [arg3]));
        return arg1_10.authenticateControllerAsync({
          applicationKey: app_key,
          oauthVersion: 2,
          controllerCommonName: arg1_8
        }).then(arg1_11 => {
          if (Array.isArray(arg1_11) && arg1_11[0].return) {
            stats.increment("brokerOauthToken");
            resolve_3(arg1_11[0].return);
          } else reject_3(new Error("Bad output from authentication service: " + arg1_11[1]));
        });
      }).catch(function (error_3) {
        reject_3(error_3);
      });
    }).timeout(15000);
  }).catch(function (error_4) {
    reset();
    stats.increment("brokerOauthTokenError");
    throw error_4;
  });
}
exports.token = function () {
  var value_5 = tokenCache.get("token");
  if (value_5 == undefined) {
    return loadCerts().then(function () {
      return getToken(config.get("systemCommonName"), certFileString, caFileString);
    }).then(function (arg1_12) {
      tokenCache.set("token", arg1_12, arg1_12.validSeconds - 100);
      return arg1_12;
    });
  } else {
    return Promise.resolve(value_5);
  }
};
router.get("/api/v1/ws/token", rh.requireAuth("/director-readonly"), function (req, res) {
  if (req.query.RESET != undefined) {
    reset();
  }
  exports.token().then(function (arg1_13) {
    res.send(arg1_13);
  }).catch(function (error_5) {
    res.status(400).send({
      error: error_5
    });
  });
});
