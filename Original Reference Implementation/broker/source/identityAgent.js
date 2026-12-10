// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var Promise = require("bluebird");
var router = require("express").Router();
var sift = require("sift");
var rh = require("./routeHelper");
var logger = require("./logger");
var director = require("./director");
var _ = require("lodash");
var Joi = require("joi");
var itemsRoutes = null;
var agentItem;
exports.init = function () {
  itemsRoutes = require("./itemsRoutes");
  director.on("bProjectLoaded", function (arg1) {
    logger.info("Project Loaded - Identity Agent id cache cleared.");
    agentItem = null;
  });
  director.on("OnPIP", function (arg1_2) {
    logger.info("PIP received - Identity Agent id cache cleared.");
    agentItem = null;
  });
  director.on("OnProjectNew", function (arg1_3) {
    logger.info("OnProjectNew received - Identity Agent id cache cleared.");
    agentItem = null;
  });
  return router;
};
function getAgentItem() {
  return new Promise(function (resolve_2, reject_2) {
    if (agentItem) {
      resolve_2(agentItem);
    } else if (director.ItemTable) {
      agentItem = director.Items.projectItems.find({
        control: "control4_agent_identity"
      })[0];
      if (agentItem) {
        resolve_2(agentItem);
      } else {
        reject_2(new Error("No identity agent present."));
      }
    } else {
      reject_2(new Error("Unable to use identity agent until director is connected."));
    }
  });
}
function checkAgent(arg1_4, arg2, arg3) {
  getAgentItem().then(function (arg1_5) {
    if (!arg1_4.locals) arg1_4.locals = {};
    arg1_4.locals.id = arg1_5.id;
  }).catch(function (error_2) {
    arg2.status(404).send({
      error: error_2.message
    });
    return;
  }).finally(function () {
    arg3();
  });
}
var getUsers = exports.getUsers = function () {
  return getAgentItem().then(function (arg1_6) {
    return director.sendDeviceCommandPromise(arg1_6.id, "GET_USERS", {});
  }).then(function (arg1_7) {
    var value = rh.parser.toJson(arg1_7, {
      sanitize: false,
      object: true,
      coerce: true
    });
    value = rh.getDerefValue("c4soap.users.user", value, true);
    return value;
  });
};
var updateUser = exports.updateUser = function (arg1_8) {
  return getAgentItem().then(function (arg1_9) {
    return director.sendDeviceCommandPromise(arg1_9.id, "UPDATE_USER", arg1_8);
  });
};
var addUser = exports.addUser = function (arg1_10) {
  return getAgentItem().then(function (arg1_11) {
    return director.sendDeviceCommandPromise(arg1_11.id, "ADD_USER", arg1_10);
  });
};
var removeUser = exports.removeUser = function (arg1_12) {
  return getAgentItem().then(function (arg1_13) {
    return director.sendDeviceCommandPromise(arg1_13.id, "REMOVE_USER", arg1_12);
  });
};
var authenticateUserPassword = exports.authenticateUserPassword = function (USERNAMEArg, EMAILArg, arg3_2) {
  return getAgentItem().then(function (arg1_14) {
    var value_2 = {
      PASSWORD: arg3_2
    };
    if (USERNAMEArg) value_2.USERNAME = USERNAMEArg;
    if (EMAILArg) value_2.EMAIL = EMAILArg;
    return director.sendDeviceCommandPromise(arg1_14.id, "AUTHENTICATE_USER_PASSWORD", value_2);
  }).then(function (arg1_15) {
    var value_3 = rh.parser.toJson(arg1_15, {
      sanitize: false,
      object: true,
      coerce: true
    });
    return {
      authenticated: value_3.c4soap.authenticated
    };
  });
};
var authenticateUserPin = exports.authenticateUserPin = function (USERNAMEArg_2, EMAILArg_2, arg3_3) {
  return getAgentItem().then(function (arg1_16) {
    var value_4 = {
      PIN: arg3_3
    };
    if (USERNAMEArg_2) value_4.USERNAME = USERNAMEArg_2;
    if (EMAILArg_2) value_4.EMAIL = EMAILArg_2;
    return director.sendDeviceCommandPromise(arg1_16.id, "AUTHENTICATE_USER_PIN", value_4);
  }).then(function (arg1_17) {
    var value_5 = rh.parser.toJson(arg1_17, {
      sanitize: false,
      object: true,
      coerce: true
    });
    return {
      authenticated: value_5.c4soap.authenticated
    };
  });
};
router.get("/users", checkAgent, rh.requireAuth("/director-readonly"), function (req, res) {
  getUsers().then(function (arg1_18) {
    res.send(arg1_18);
  }).catch(function (error_3) {
    logger.error("GET_USERS error: " + JSON.stringify(error_3));
    res.status(500).send({
      error: error_3.message
    });
  });
});
router.post("/users", checkAgent, rh.requireAuth("/director-readonly"), function (req_2, res_2) {
  var keys_2 = Joi.object().keys({
    USERNAME: Joi.string().alphanum().min(3).max(30).required(),
    DISPLAY_NAME: Joi.string(),
    EMAIL: Joi.string(),
    PIN: Joi.string(),
    PIN_REQUIRED: Joi.boolean(),
    PASSWORD: Joi.string(),
    ACTIVE: Joi.boolean(),
    SUPERUSER: Joi.boolean()
  });
  var value_6 = {};
  for (let value_8 of Object.keys(req_2.body)) {
    value_6[value_8.toUpperCase()] = req_2.body[value_8];
  }
  req_2.body = value_6;
  var value_7 = Joi.validate(req_2.body, keys_2);
  if (value_7.error) {
    res_2.status(400).send({
      error: value_7.error.message
    });
    return;
  }
  getUsers().then(function (arg1_19) {
    var value_9 = sift({
      username: req_2.body.USERNAME
    }, arg1_19);
    if (value_9 && value_9[0]) {
      res_2.status(400).send({
        error: "User " + req_2.body.USERNAME + " already exists."
      });
    } else {
      addUser(req_2.body).then(function (arg1_20) {
        return getUsers().then(function (arg1_21) {
          var value_10 = sift({
            username: req_2.body.USERNAME
          }, arg1_21);
          if (value_10 && value_10[0]) {
            res_2.send(value_10[0]);
          }
        });
      }).catch(function (error_4) {
        logger.error("UPDATE_USER error: " + JSON.stringify(error_4));
        res_2.status(500).send({
          error: error_4.message
        });
      });
    }
  });
});
router.delete("/users/:user", checkAgent, rh.requireAuth("/director-readonly"), function (req_3, res_3) {
  getUsers().then(function (arg1_22) {
    var value_11 = sift({
      username: req_3.params.user
    }, arg1_22);
    if (value_11 && value_11[0]) {
      return removeUser({
        USERNAME: req_3.params.user
      }).then(function () {
        res_3.send({});
      });
    } else {
      res_3.status(404).send({
        error: "No user " + req_3.params.user + " found."
      });
    }
  }).catch(function (error_5) {
    logger.error("remove user error: " + JSON.stringify(error_5));
    res_3.status(500).send({
      error: error_5.message
    });
  });
});
router.get("/users/:user", checkAgent, rh.requireAuth("/director-readonly"), function (req_4, res_4) {
  getUsers().then(function (arg1_23) {
    var value_12 = sift({
      username: req_4.params.user
    }, arg1_23);
    if (value_12 && value_12[0]) {
      res_4.send(value_12[0]);
    } else {
      res_4.status(404).send({
        error: "No user " + req_4.params.user + " found."
      });
    }
  }).catch(function (error_6) {
    logger.error("GET_USERS error: " + JSON.stringify(error_6));
    res_4.status(500).send({
      error: error_6.message
    });
  });
});
router.put("/users/:user", checkAgent, rh.requireAuth("/director"), function (req_5, res_5) {
  var keys_3 = Joi.object().keys({
    USERNAME: Joi.string().alphanum().min(3).max(30).required(),
    NEW_USERNAME: Joi.string().alphanum().min(3).max(30),
    DISPLAY_NAME: Joi.string(),
    EMAIL: Joi.string(),
    PASSWORD: Joi.string(),
    PIN: Joi.string(),
    PIN_REQUIRED: Joi.boolean(),
    ACTIVE: Joi.boolean(),
    SUPERUSER: Joi.boolean()
  });
  var value_13 = {};
  for (let value_15 of Object.keys(req_5.body)) {
    value_13[value_15.toUpperCase()] = req_5.body[value_15];
  }
  req_5.body = value_13;
  req_5.body.USERNAME = req_5.params.user;
  var value_14 = Joi.validate(req_5.body, keys_3);
  if (value_14.error) {
    res_5.status(400).send({
      error: value_14.error.message
    });
    return;
  }
  updateUser(req_5.body).then(function () {
    res_5.send({
      result: "success"
    });
  }).catch(function (error_7) {
    logger.error("UPDATE_USER error: " + JSON.stringify(error_7));
    res_5.status(500).send({
      error: error_7.message
    });
  });
});
router.post("/authenticate", checkAgent, rh.requireAuth("/director-readonly"), function (req_6, res_6) {
  const value_17 = Joi.object({
    username: Joi.string(),
    email: Joi.string(),
    password: Joi.string(),
    pin: Joi.string()
  }).rename("user", "username", {
    ignoreUndefined: true
  }).or("email", "username").or("pin", "password");
  var value_16 = Joi.validate(req_6.body, value_17);
  if (value_16.error) {
    res_6.status(400).send({
      error: value_16.error.message
    });
    return;
  }
  var {username, email, password, pin} = req_6.body;
  if (!username) username = req_6.body.user;
  if (password) {
    authenticateUserPassword(username, email, password).then(function (arg1_24) {
      res_6.send(arg1_24);
    }).catch(function (error_8) {
      logger.error("AUTHENTICATE_USER_PASSWORD error: " + JSON.stringify(error_8));
      res_6.status(500).send({
        error: error_8.message
      });
    });
  }
  if (pin) {
    authenticateUserPin(username, email, pin).then(function (arg1_25) {
      res_6.send(arg1_25);
    }).catch(function (error_9) {
      logger.error("AUTHENTICATE_USER_PIN error: " + JSON.stringify(error_9));
      res_6.status(500).send({
        error: error_9.message
      });
    });
  }
});
var getLocationPreferences = exports.getLocationPreferences = function (arg1_26, arg2_2, arg3_4, arg4) {
  return getAgentItem().then(function (arg1_27) {
    return director.sendDeviceCommandPromise(arg1_27.id, "GET_LOCATION_PREFERENCES", {
      USERNAME: arg1_26,
      LOCATION_ID: arg3_4,
      IDS: arg4,
      EMAIL: arg2_2
    });
  }).then(function (arg1_28) {
    var value_18 = rh.parser.toJson(arg1_28, {
      sanitize: false,
      object: true,
      coerce: true
    });
    value_18 = rh.getDerefValue("c4soap.location_preferences", value_18, false);
    return value_18;
  });
};
router.get("/location_preferences", checkAgent, rh.requireAuth("/director-readonly"), function (req_7, res_7) {
  var IDS_2 = req_7.query.IDS;
  var value_19 = (req_7.query.LOCATION_IDS || "").split(/,/);
  var value_20 = req_7.query.USERNAME || "primaryuser";
  var EMAIL_2 = req_7.query.EMAIL;
  var items = _.map(director.Items.projectItems.find({
    type: 8
  }), "id");
  var value_21 = Promise.resolve();
  if (value_19[0] != "") {
    value_21 = Promise.each(value_19, function (arg1_29) {
      if (items.indexOf(Number(arg1_29)) == -1) return Promise.reject(new Error("Unknown Room Id " + arg1_29));
    });
  } else value_19 = items;
  var value_22 = {};
  return value_21.then(function () {
    return Promise.map(value_19, function (arg1_30) {
      return getLocationPreferences(value_20, EMAIL_2, arg1_30, IDS_2).then(function (arg1_31) {
        value_22[Number(arg1_30)] = arg1_31;
      });
    });
  }).then(function () {
    res_7.send(value_22);
  }).catch(function (error_10) {
    logger.error("getAllLocationPreferences error: " + JSON.stringify(error_10));
    res_7.status(500).send({
      error: error_10.message
    });
  });
});
router.get("/datatoui", rh.requireAuth("/director-readonly"), checkAgent, rh.parseQ, function (req_8, res_8) {
  itemsRoutes.itemDataToUI(req_8, res_8);
});
router.get("/datatoui/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
