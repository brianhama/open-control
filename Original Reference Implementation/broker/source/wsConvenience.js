// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var _ = require("lodash");
var router = require("express").Router();
var Promise = require("bluebird");
var request = Promise.promisifyAll(require("request"));
var rh = require("./routeHelper.js");
const ph = require("./programmingHelper");
var Path = require("path");
var os = require("os");
var fs = require("fs");
var child_process = require("child_process");
var jwt = require("jsonwebtoken");
var _ = require("lodash");
var sysman = require("./sysman");
var config = require("./config");
var logger = require("./logger");
var identityAgent = require("./identityAgent");
var director = require("./director");
exports.developerModeToken = null;
var devJwtPath = null;
exports.init = function () {
  devJwtPath = Path.join(os.tmpdir(), "devJwt");
  try {
    exports.developerModeToken = fs.readFileSync(devJwtPath, "utf8");
  } catch (error_2) {}
  exports.brokerOauth = require("./brokerOauth.js");
  router.use("", exports.brokerOauth.init());
  return router;
};
var _baseC4WebServicesURLs = {
  Prod: {
    url: "https://apis.control4.com",
    reflectorUrl: "https://reflector.control4.com"
  },
  Beta2: {
    url: "https://apis-beta2.control4.com",
    reflectorUrl: "https://reflector-beta2.control4.com"
  },
  Devint: {
    url: "https://apis-devint.control4.com",
    reflectorUrl: "https://reflector-devint.control4.com"
  },
  PQA: {
    url: "https://apis-pqa.control4.com",
    reflectorUrl: "https://reflector-pqa.control4.com"
  },
  PQA2: {
    url: "https://apis-pqa2.control4.com",
    reflectorUrl: "https://reflector-pqa2.control4.com"
  },
  Beta: {
    url: "https://apis-beta.control4.com",
    reflectorUrl: "https://reflector-beta.control4.com"
  }
};
function getAccountCurrent(arg1, arg2) {
  return request.getAsync({
    url: arg2 + "/account/v3/rest/accounts/current",
    json: true,
    auth: {
      bearer: arg1
    }
  }).then(function (arg1_2) {
    if (arg1_2.body && arg1_2.body.C4ErrorResponse) {
      return Promise.reject(new WSError(arg1_2.body.C4ErrorResponse));
    }
    return Promise.resolve(arg1_2.body);
  });
}
function replaceHref(arg1_3, arg2_2) {
  return request.getAsync({
    url: arg2_2,
    json: true,
    auth: {
      bearer: arg1_3
    }
  }).then(function (arg1_4) {
    if (arg1_4.body && arg1_4.body.C4ErrorResponse) {
      return Promise.reject(new WSError(arg1_4.body.C4ErrorResponse));
    }
    return Promise.resolve(arg1_4.body);
  });
}
function getUserCurrent(arg1_5, arg2_3, arg3) {
  return request.getAsync({
    url: arg2_3 + "/account/v2/rest/accounts/" + arg3 + "/users/current",
    json: true,
    auth: {
      bearer: arg1_5
    }
  }).then(function (arg1_6) {
    if (arg1_6.body && arg1_6.body.C4ErrorResponse) {
      return Promise.reject(new WSError(arg1_6.body.C4ErrorResponse));
    }
    return Promise.resolve(arg1_6.body);
  });
}
function getPermissionsForToken(arg1_7, arg2_4) {
  return request.getAsync({
    url: arg2_4 + "/authentication/v1/rest/authorization",
    json: true,
    auth: {
      bearer: arg1_7
    }
  }).then(function (arg1_8) {
    if (arg1_8.body && arg1_8.body.C4ErrorResponse) {
      return Promise.reject(new WSError(arg1_8.body.C4ErrorResponse));
    }
    return Promise.resolve(arg1_8.body);
  });
}
function validateTokenWithLocator(arg1_9, arg2_5) {
  return request.getAsync({
    url: arg2_5 + "/locator/v1/rest/locations/Account",
    json: true,
    auth: {
      bearer: arg1_9
    }
  }).then(function (arg1_10) {
    if (arg1_10.body && arg1_10.body.C4ErrorResponse) {
      return Promise.reject(new WSError(arg1_10.body.C4ErrorResponse));
    }
    return Promise.resolve(arg1_10.body);
  });
}
function getUrlFromRealm(arg1_11) {
  var value = getEnvironmentFromJwtRealm(arg1_11);
  var value_2 = _.findKey(_baseC4WebServicesURLs, function (arg1_12, arg2_6) {
    return arg2_6.toLowerCase() == value;
  });
  if (value_2 && _baseC4WebServicesURLs[value_2]) {
    return _baseC4WebServicesURLs[value_2].url;
  } else {
    throw new Error("Can't get URL from realm, no such environment \"" + value + "\"");
  }
}
router.get("/api/v1/jwt/account", rh.requireAuth("/director-readonly"), function (req, res) {
  if (!res.locals.jwtDecoded.Realm) return res.status(403).send({
    error: "Must authenticate with web services to view account information."
  });
  var value_3 = getUrlFromRealm(res.locals.jwtDecoded.Realm);
  getAccountCurrent(res.locals.jwt, value_3).then(function (arg1_13) {
    var items = [];
    _.each(arg1_13, function (arg1_14, arg2_7) {
      if (req.query.hasOwnProperty(arg2_7.toUpperCase()) && arg1_13[arg2_7].href) {
        items.push(replaceHref(res.locals.jwt, arg1_13[arg2_7].href).then(function (arg1_15) {
          arg1_13[arg2_7] = arg1_15;
        }));
      }
    });
    return Promise.all(items).then(function () {
      res.send(arg1_13);
    });
  }).catch(WSError, function (error_3) {
    logger.warn("ws error received getting JWT", error_3.message, ", details: ", error_3.details);
    res.status(error_3.code).send({
      error: error_3.message,
      details: error_3.details
    });
  }).catch(function (error_4) {
    res.status(400).send({
      error: error_4.message
    });
  });
});
router.get("/api/v1/jwt/user", rh.requireAuth("/director-readonly"), function (req_2, res_2) {
  if (!res_2.locals.jwtDecoded.Realm) return res_2.status(403).send({
    error: "Must authenticate with web services to view account information."
  });
  var value_4 = getUrlFromRealm(res_2.locals.jwtDecoded.Realm);
  getAccountCurrent(res_2.locals.jwt, value_4).then(function (arg1_16) {
    return getUserCurrent(res_2.locals.jwt, value_4, arg1_16.id);
  }).then(function (arg1_17) {
    res_2.send(arg1_17);
  }).catch(WSError, function (error_5) {
    logger.warn("ws error received getting JWT", error_5.message, ", details: ", error_5.details);
    res_2.status(error_5.code).send({
      error: error_5.message,
      details: error_5.details
    });
  }).catch(function (error_6) {
    res_2.status(400).send({
      error: error_6.message
    });
  });
});
router.get("/api/v1/jwt/permissions", rh.requireAuth("/director-readonly"), function (req_3, res_3) {
  if (!res_3.locals.jwtDecoded.Realm) return res_3.status(403).send({
    error: "Must authenticate with web services to view permissions information. Missing/invalid JWT."
  });
  var value_5 = getUrlFromRealm(res_3.locals.jwtDecoded.Realm);
  getPermissionsForToken(res_3.locals.jwtDecoded.AuthToken, value_5).then(function (arg1_18) {
    res_3.send(arg1_18);
  }).catch(WSError, function (error_7) {
    logger.warn("ws error received getting JWT", error_7.message, ", details: ", error_7.details);
    res_3.status(error_7.code).send({
      error: error_7.message,
      details: error_7.details
    });
  }).catch(function (error_8) {
    res_3.status(400).send({
      error: error_8.message
    });
  });
});
router.get("/api/v1/jwt/validate", rh.requireAuth("/director-readonly"), function (req_4, res_4) {
  if (!res_4.locals.jwtDecoded.Realm) return res_4.status(403).send({
    error: "Must authenticate with web services to view permissions information. Missing/invalid JWT."
  });
  var value_6 = getUrlFromRealm(res_4.locals.jwtDecoded.Realm);
  validateTokenWithLocator(res_4.locals.jwt, value_6).then(function (arg1_19) {
    res_4.send({
      jwtDecoded: res_4.locals.jwtDecoded,
      permissions: arg1_19
    });
  }).catch(WSError, function (error_9) {
    logger.warn("ws error received validating JWT", error_9.message, ", details: ", error_9.details);
    res_4.status(error_9.code).send({
      error: error_9.message,
      details: error_9.details
    });
  }).catch(function (error_10) {
    res_4.status(400).send({
      error: error_10.message
    });
  });
});
router.get("/api/v1/jwt/html", function (req_5, res_5) {
  res_5.locals.query = req_5.query;
  res_5.render("getJWT", {
    title: "jwt",
    open: "<*",
    close: "*>"
  });
});
function WSError(arg1_20) {
  if (typeof arg1_20 == "object") {
    this.message = arg1_20.message || "";
    this.details = arg1_20.details || "";
    this.name = "WSErorr";
    this.code = arg1_20.code;
  }
}
util.inherits(WSError, Error);
function getEnv(arg1_21) {
  return new Promise(function (resolve_2, reject_2) {
    if (arg1_21.body.env) {
      logger.info("Using env=" + arg1_21.body.env + " from request params");
      resolve_2(arg1_21.body.env);
    } else if (process.platform == "darwin") {
      resolve_2(config.get("env"));
    } else {
      getEnvironment().then(function (arg1_22) {
        _.findKey(_baseC4WebServicesURLs, function (arg1_23, arg2_8) {
          if (arg2_8.toLowerCase() == arg1_22) {
            logger.info("Using env=" + arg2_8 + " from detected controller environment");
            resolve_2(arg2_8);
            return true;
          } else {
            return false;
          }
        });
      }).catch(function (error_11) {
        reject_2(error_11);
      });
    }
  }).then(function (arg1_24) {
    var value_7 = _baseC4WebServicesURLs[arg1_24];
    if (value_7) {
      baseURL = value_7.url;
    } else {
      logger.info("Using env=Prod, unable to detect controller environment");
      baseURL = _baseC4WebServicesURLs.Prod.url;
    }
    return baseURL;
  });
}
router.post("/api/v1/jwt", function (req_6, res_6) {
  var email_2 = req_6.body.email;
  var pwd_2 = req_6.body.pwd;
  var dev_2 = req_6.body.dev;
  var value_8 = "";
  if (typeof dev_2 != "undefined") {
    dev_2 = rh.stringToBoolean(dev_2);
  }
  if (dev_2 == false) {
    exports.developerModeToken = null;
    if (fs.existsSync(devJwtPath)) {
      fs.unlinkSync(devJwtPath);
    }
    logger.info("developerMode is now off");
  }
  if (req_6.body.applicationkey && req_6.body.applicationkey != "") value_8 = req_6.body.applicationkey;
  var value_9 = "c4-0123456789abcdef0123456789abcdef";
  var value_10 = "iOS";
  var value_11 = "7.1";
  var value_12 = "x86_64";
  var value_13 = "3.4.0";
  var email_2_2 = email_2;
  var value_14 = {
    userInfo: {
      applicationKey: value_8,
      password: pwd_2,
      userName: email_2
    },
    oauthVersion: "2"
  };
  var value_15;
  getEnv(req_6).then(function (value_15Arg) {
    value_15 = value_15Arg;
    return request.postAsync({
      url: value_15 + "/authentication/v2/rest/user",
      json: value_14,
      contentType: "application/json; charset=utf-8"
    });
  }).then(function (arg1_25) {
    if (arg1_25.body && arg1_25.body.token) return Promise.resolve(arg1_25.body.token); else if (arg1_25.body && arg1_25.body.C4ErrorResponse) {
      return Promise.reject(new WSError(arg1_25.body.C4ErrorResponse));
    }
  }).then(function (arg1_26) {
    var value_16 = {
      serviceInfo: {
        commonName: config.get("systemCommonName"),
        services: ["director", "sysman"].join()
      }
    };
    var value_17 = {
      Authorization: "Bearer " + arg1_26,
      Accept: "application/json"
    };
    return request.postAsync({
      url: value_15 + "/authentication/v2/rest/authorization",
      headers: value_17,
      json: value_16
    });
  }).then(function (arg1_27) {
    if (arg1_27.body.token && dev_2) {
      exports.developerModeToken = arg1_27.body.token;
      fs.writeFileSync(devJwtPath, exports.developerModeToken);
      logger.info("developerMode is now on");
    }
    res_6.send(arg1_27.body);
  }).catch(WSError, function (error_12) {
    logger.warn("ws error received getting JWT", error_12.message, ", details: ", error_12.details);
    res_6.status(error_12.code).send({
      error: error_12.message,
      details: error_12.details
    });
  }).catch(function (error_13) {
    logger.warn("error received getting JWT", error_13.message, ", stack: ", error_13.stack);
    res_6.status(400).send({
      error: error_13.message
    });
  });
});
router.put("/api/v1/developerMode", rh.requireAuth("/director"), function (req_7, res_7) {
  if (req_7.body.developerMode) {
    exports.developerModeToken = res_7.locals.jwt;
    fs.writeFileSync(devJwtPath, exports.developerModeToken);
    logger.info("developerMode is now on");
  } else {
    exports.developerModeToken = null;
    if (fs.existsSync(devJwtPath)) {
      fs.unlinkSync(devJwtPath);
    }
    logger.info("developerMode is now off");
  }
  res_7.send({
    developerMode: exports.developerModeToken != null
  });
});
function buildJwt(arg1_28, arg2_9, arg3_2, arg4) {
  var value_18 = {
    CommonName: config.get("systemCommonName"),
    Services: "director,sysman",
    UserName: arg1_28,
    Permissions: "/sysman,/director"
  };
  if (arg4) {
    value_18.Permissions = "/director-readonly,/sysman-readonly";
  }
  var value_19 = {
    algorithm: "RS256",
    expiresIn: arg3_2 * 60
  };
  if (arg3_2 < 0) {
    delete value_19.expiresIn;
    value_18.exp = -arg3_2;
    value_18.iat = 0;
  }
  return jwt.sign(value_18, arg2_9, value_19);
}
router.get("/api/v1/localjwt", rh.requireAuth(), function (req_8, res_8) {
  res_8.send(res_8.locals.jwtDecoded);
});
router.post("/api/v1/localjwt", function (req_9, res_9) {
  var dev_3 = req_9.body.dev;
  if (typeof dev_3 != "undefined") {
    dev_3 = rh.stringToBoolean(dev_3);
  }
  var value_20 = 24 * 60;
  var expired_2 = req_9.body.expired;
  if (typeof expired_2 != "undefined") {
    expired_2 = Number(expired_2);
    if (expired_2 < 100) value_20 = -expired_2;
  }
  if (dev_3 == false) {
    exports.developerModeToken = null;
    if (fs.existsSync(devJwtPath)) {
      fs.unlinkSync(devJwtPath);
    }
    logger.info("developerMode is now off");
  }
  var {email, user, password, pin} = req_9.body;
  function helper(arg1_29, arg2_10) {
    if (director.directorId != 0) {
      res_9.status(401).send({
        error: "Unauthorized",
        details: "Controller identified so root password authentication is disabled."
      });
      return;
    } else {
      if (arg2_10 === "t0talc0ntr0l4!") {
        var value_23 = buildJwt(arg1_29, config.get("httpsCertContent"), value_20);
        res_9.send({
          token: value_23
        });
        if (dev_3) {
          exports.developerModeToken = value_23;
          fs.writeFileSync(devJwtPath, exports.developerModeToken);
          logger.info("developerMode is now on");
        }
      } else {
        res_9.status(401).send({
          error: "Unauthorized",
          details: "Incorrect password"
        });
      }
    }
  }
  var value_21 = req_9.connection.getPeerCertificate ? req_9.connection.getPeerCertificate() : null;
  if (password) {
    if (!email && !user || user == "root") {
      helper("root", password);
    } else {
      var value_22;
      if (director.isInitialized) {
        if (pin) {
          value_22 = identityAgent.authenticateUserPin(user, email, pin);
        } else {
          value_22 = identityAgent.authenticateUserPassword(user, email, password);
        }
      } else value_22 = Promise.resolve({
        authenticated: false
      });
      value_22.then(function (arg1_30) {
        if (arg1_30.authenticated) {
          identityAgent.getUsers().then(function (arg1_31) {
            for (let value_25 of arg1_31) {
              if (value_25.username == user) {
                let value_26 = true;
                if (value_25.superuser) value_26 = false;
                var value_24 = buildJwt(user | email, config.get("httpsCertContent"), value_20, value_26);
                res_9.send({
                  token: value_24
                });
                if (dev_3) {
                  exports.developerModeToken = value_24;
                  fs.writeFileSync(devJwtPath, exports.developerModeToken);
                  logger.info("developerMode is now on");
                }
              }
            }
          });
        } else {
          res_9.status(401).send({
            error: "Unauthorized",
            details: "User not allowed."
          });
        }
      }).catch(function (error_14) {
        res_9.status(500).send({
          error: "Internal Server Error",
          details: error_14
        });
      });
      ;
    }
  } else if (req_9.headers["x-ssl-cert-client_s_dn"]) {
    if (req_9.headers["x-ssl-cert-verify"] == "SUCCESS" && req_9.headers["x-ssl-cert-client_s_dn"]) {
      let value_27 = buildJwt(req_9.headers["x-ssl-cert-client_s_dn"], config.get("httpsCertContent"), value_20);
      res_9.send({
        token: value_27
      });
      if (dev_3) {
        exports.developerModeToken = value_27;
        fs.writeFileSync(devJwtPath, exports.developerModeToken);
        logger.info("developerMode is now on");
      }
      logger.info("Generated token for " + req_9.headers["x-ssl-cert-client_s_dn"]);
      exports.handleAccessLogsForComposerPro(value_27);
    } else {
      res_9.status(401).send({
        error: "Unauthorized",
        details: "Client certificate is not valid"
      });
      logger.info("Unable to authorize token for client cert " + req_9.headers["x-ssl-cert-client_s_dn"]);
    }
  } else if (value_21) {
    if (req_9.client.authorized) {
      let value_28 = buildJwt(value_21.subject.CN, config.get("httpsCertContent"), value_20);
      logger.info("Generated token for " + value_21.subject.CN);
      if (dev_3) {
        exports.developerModeToken = value_28;
        fs.writeFileSync(devJwtPath, exports.developerModeToken);
        logger.info("developerMode is now on");
      }
      res_9.send({
        token: value_28
      });
    } else {
      res_9.status(401).send({
        error: "Unauthorized",
        details: "Client certificate is not valid"
      });
      logger.info("Unable to authorize token for client cert " + value_21.hasOwnProperty("subject") ? value_21.subject.CN : "null");
    }
  } else {
    res_9.status(401).send({
      error: "Unauthorized",
      details: "Client certificate required"
    });
    logger.info("Cannot generate token, no client cert provided");
  }
});
exports.handleAccessLogsForComposerPro = function handleAccessLogsForComposerPro(arg1_32) {
  const value_29 = ph.parseJwt(arg1_32);
  logger.debug("ComposerPro parsedJwt: ", value_29);
  const value_30 = {
    commonName: value_29.CommonName,
    username: value_29.UserName,
    appKey: "ComposerPro-Local"
  };
  if (value_30.username.includes("Remote Access Authentication")) {
    value_30.appKey = "ComposerPro-Remote";
  }
  ph.sendAccessLogsToDataLake(value_30);
};
router.get("/api/v1/localjwt/html", function (req_10, res_10) {
  res_10.locals.query = req_10.query;
  res_10.render("getLocalJWT", {
    title: "localjwt",
    open: "<*",
    close: "*>"
  });
});
exports.getEnvironment = getEnvironment = function () {
  return child_process.execAsync("registry get -k updatemanager.update_url").then(function (arg1_33) {
    var value_31 = arg1_33.match(/\/\/(.+)\.control4.com/m);
    if (value_31) {
      var value_32 = value_31[1].split("-");
      if (value_32.length == 1) {
        return "prod";
      } else {
        return value_32[1];
      }
    } else {
      throw new Error("Bad value from registry: " + updateUrl);
    }
  });
};
function getEnvironmentFromJwtRealm(arg1_34) {
  var value_33 = arg1_34.match(/(.+)\.control4.com/);
  if (value_33) {
    var value_34 = value_33[1].split("-");
    if (value_34.length == 1) {
      return "prod";
    } else {
      return value_34[1];
    }
  } else {
    throw new Error("Bad value from JWT realm: " + arg1_34);
  }
}
router.get("/api/v1/environment", rh.requireAuth("/sysman-readonly"), function (req_11, res_11) {
  getEnvironment().then(function (arg1_35) {
    res_11.send({
      environment: arg1_35
    });
  }).catch(function (error_15) {
    res_11.status(500).send({
      error: error_15.message
    });
  });
});
router.put("/api/v1/environment", rh.requireAuth("/sysman"), function (req_12, res_12) {
  var environment_2 = req_12.body.environment;
  if (!environment_2) {
    res_12.status(400).send({
      error: "No environment specified"
    });
    return;
  }
  child_process.execAsync("setupvpnhost " + environment_2).then(function (arg1_36) {
    res_12.send({
      result: arg1_36
    });
  }).catch(function (error_16) {
    res_12.status(500).send({
      error: error_16
    });
  });
});
