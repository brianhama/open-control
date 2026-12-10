// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var http = require("http");
var fs = require("fs");
var sift = require("sift");
var Promise = require("bluebird");
var ph = require("./programmingHelper.js");
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var itemsRoutes = null;
function enhanceTemplate(arg1, deviceIdArg) {
  arg1.deviceId = deviceIdArg;
  arg1.templateId = arg1.templateid;
  delete arg1.templateid;
  arg1.display = arg1.description;
  delete arg1.description;
}
function enhanceTemplates(arg1_2, arg2) {
  return Promise.each(arg1_2, function (arg1_3) {
    return enhanceTemplate(arg1_3, arg2);
  });
}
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
function checkAgent(arg1_4, arg2_2, arg3) {
  var value_2 = director.Items.projectItems.find({
    control: "control4_agent_notification"
  })[0];
  if (!value_2) {
    arg2_2.status(404).send({
      error: "No push notification agent present."
    });
    return;
  }
  if (!arg1_4.locals) arg1_4.locals = {};
  arg1_4.locals.deviceId = value_2.id;
  arg1_4.locals.projItem = value_2;
  arg3();
}
function setupRoutes() {
  itemsRoutes.addEventManagerRoutes(router, checkAgent, "");
  router.get("", checkAgent, rh.requireAuth("/director-readonly"), rh.parseQ, function (req, res) {
    var q_2 = req.locals.q;
    var fl_2 = req.locals.fl;
    helper_5(req.locals.deviceId).then(function (arg1_5) {
      return enhanceTemplates(arg1_5, req.locals.deviceId);
    }).then(function (arg1_6) {
      if (q_2) arg1_6 = sift(q_2, arg1_6);
      arg1_6 = _.compact(arg1_6);
      if (fl_2 && Array.isArray(fl_2) && fl_2.length > 0) arg1_6 = rh.filterItems(arg1_6, fl_2);
      res.send(arg1_6);
    });
  });
  router.get("/:id([0-9]+)", checkAgent, rh.requireAuth("/director-readonly"), rh.parseQ, function (req_2, res_2) {
    var q_3 = req_2.locals.q;
    var fl_3 = req_2.locals.fl;
    var id_2 = req_2.params.id;
    helper_4(req_2.locals.deviceId, id_2).then(function (arg1_7) {
      if (typeof arg1_7 == "undefined") return res_2.status(404).end();
      if (q_3) arg1_7 = sift(q_3, arg1_7);
      if (fl_3 && Array.isArray(fl_3) && fl_3.length > 0) arg1_7 = rh.filterItem(arg1_7, fl_3);
      res_2.send(arg1_7);
    });
  });
  router.get("/category_list", checkAgent, rh.requireAuth("/director-readonly"), rh.parseQ, function (req_3, res_3) {
    helper(req_3.locals.deviceId).then(function (arg1_8) {
      res_3.send(arg1_8);
    }).catch(function (error_2) {
      res_3.status(400).send({
        error: error_2.message
      });
    });
  });
  router.get("/severity_list", checkAgent, rh.requireAuth("/director-readonly"), rh.parseQ, function (req_4, res_4) {
    helper_2(req_4.locals.deviceId).then(function (arg1_9) {
      res_4.send(arg1_9);
    }).catch(function (error_3) {
      res_4.status(400).send({
        error: error_3.message
      });
    });
  });
  router.get("/attachment_provider_list", checkAgent, rh.requireAuth("/director-readonly"), rh.parseQ, function (req_5, res_5) {
    helper_3(req_5.locals.deviceId).then(function (arg1_10) {
      res_5.send(arg1_10);
    }).catch(function (error_4) {
      res_5.status(400).send({
        error: error_4.message
      });
    });
  });
  function helper(arg1_11) {
    return director.sendDeviceCommandPromise(arg1_11, "GET_CATEGORY_LIST", {}).then(function (arg1_12) {
      var value_3 = rh.parser.toJson(arg1_12, {
        sanitize: false,
        object: true,
        coerce: true
      });
      value_3 = rh.getDerefValue("c4soap.categories.category", value_3, true);
      return value_3;
    });
  }
  function helper_2(arg1_13) {
    return director.sendDeviceCommandPromise(arg1_13, "GET_SEVERITY_LIST", {}).then(function (arg1_14) {
      var value_4 = rh.parser.toJson(arg1_14, {
        sanitize: false,
        object: true,
        coerce: true
      });
      value_4 = rh.getDerefValue("c4soap.severities.severity", value_4, true);
      return value_4;
    });
  }
  function helper_3(arg1_15) {
    return director.sendDeviceCommandPromise(arg1_15, "GET_ATTACHMENT_PROVIDER_LIST", {}).then(function (arg1_16) {
      var value_5 = rh.parser.toJson(arg1_16, {
        sanitize: false,
        object: true,
        coerce: true
      });
      value_5 = rh.getDerefValue("c4soap.attachment_providers.attachment_provider", value_5, true);
      return value_5;
    });
  }
  function helper_4(arg1_17, arg2_3) {
    return director.sendDeviceCommandPromise(arg1_17, "GET_TEMPLATE", {
      TEMPLATE_ID: arg2_3
    }).then(function (arg1_18) {
      var value_6 = rh.parser.toJson(arg1_18, {
        sanitize: false,
        object: true,
        coerce: true
      });
      value_6 = rh.getDerefValue("c4soap.template", value_6, true);
      return value_6;
    });
  }
  function helper_5(arg1_19) {
    return director.sendDeviceCommandPromise(arg1_19, "GET_TEMPLATE_LIST", {}).then(function (arg1_20) {
      var value_7 = rh.parser.toJson(arg1_20, {
        sanitize: false,
        object: true,
        coerce: true
      });
      value_7 = rh.getDerefValue("c4soap.templates.template", value_7, true);
      return value_7;
    });
  }
  router.post("", checkAgent, rh.requireAuth("/director"), function (req_6, res_6) {
    var body_2 = req_6.body;
    if (!body_2) {
      return res_6.status(400).send({
        error: "Empty template defintion"
      });
    }
    if (!body_2.name) {
      return res_6.status(400).send({
        error: "Empty template name"
      });
    }
    if (!body_2.category) {
      return res_6.status(400).send({
        error: "Empty template category"
      });
    }
    if (!body_2.severity) {
      return res_6.status(400).send({
        error: "Empty template severity"
      });
    }
    var value_8 = "<template>" + "<name>" + body_2.name + "</name>" + "<category>" + body_2.category + "</category>" + "<severity>" + body_2.severity + "</severity>" + "<subject>" + (body_2.subject || "") + "</subject>" + "<message>" + (body_2.message || "") + "</message>" + "<timestamp>" + (body_2.timestamp || "") + "</timestamp>" + "</template>";
    helper_5(req_6.locals.deviceId).then(function (arg1_21) {
      var value_9 = sift({
        name: body_2.name
      }, arg1_21);
      if (value_9.length == 0) {
        var value_10 = director.onDataToUIWithTimeout(req_6.locals.deviceId, function (arg1_22) {
          if (arg1_22.data && arg1_22.data.template_added && arg1_22.data.template_added.template) {
            value_10({
              clear: true,
              removeListener: true
            });
            var template_2 = arg1_22.data.template_added.template;
            enhanceTemplate(template_2, req_6.locals.deviceId);
            res_6.send(template_2);
          }
        }, function (arg1_23) {
          res_6.status(400).send({
            error: "Timeout Adding Push Notification Template"
          });
        }, 10000);
        director.sendDeviceCommandPromise(req_6.locals.deviceId, "ADD_TEMPLATE", {
          TEMPLATE_XML: {
            type: "XML",
            value: value_8
          }
        });
      } else {
        return res_6.status(400).send({
          error: "Unable to add push notification: A push notification with the name " + body_2.name + " already exists."
        });
      }
    });
  });
  router.put("", checkAgent, rh.requireAuth("/director"), function (req_7, res_7) {
    var body_3 = req_7.body;
    if (!body_3) {
      return res_7.status(400).send({
        error: "Empty notification defintion"
      });
    }
    if (!body_3.category) {
      return res_7.status(400).send({
        error: "Empty notification category"
      });
    }
    if (!body_3.severity) {
      return res_7.status(400).send({
        error: "Empty notification severity"
      });
    }
    var value_11 = "<template>" + "<category>" + body_3.category + "</category>" + "<severity>" + body_3.severity + "</severity>" + "<subject>" + (body_3.subject || "") + "</subject>" + "<message>" + (body_3.message || "") + "</message>" + "<timestamp>" + (body_3.timestamp || "") + "</timestamp>" + "</template>";
    var value_12 = director.onDataToUIWithTimeout(req_7.locals.deviceId, function (arg1_24) {
      if (arg1_24.data && arg1_24.data.notification_sent) {
        value_12({
          clear: true,
          removeListener: true
        });
        res_7.send({
          status: arg1_24.data.notification_sent
        });
      }
    }, function (arg1_25) {
      res_7.status(400).send({
        error: "Timeout sending push notification"
      });
    }, 10000);
    director.sendDeviceCommandPromise(req_7.locals.deviceId, "SEND_NOTIFICATION", {
      NOTIFICATION_XML: {
        type: "XML",
        value: value_11
      }
    });
  });
  router.post("/:templateId([0-9]+)", checkAgent, rh.requireAuth("/director"), function (req_8, res_8) {
    var body_4 = req_8.body;
    var number = Number(req_8.params.templateId);
    if (!body_4) {
      return res_8.status(400).send({
        error: "Empty template defintion"
      });
    }
    helper_5(req_8.locals.deviceId).then(function (arg1_26) {
      var value_13 = sift({
        templateid: number
      }, arg1_26);
      if (value_13.length == 0) {
        return res_8.status(400).send({
          error: "Unable to modify push notification."
        });
      } else {
        value_13 = value_13[0];
        if (typeof body_4.name == "undefined") body_4.name = value_13.name;
        if (typeof body_4.category == "undefined") body_4.category = value_13.category;
        if (typeof body_4.severity == "undefined") body_4.severity = value_13.severity;
        if (typeof body_4.subject == "undefined") body_4.subject = value_13.subject;
        if (typeof body_4.message == "undefined") body_4.message = value_13.message;
        if (typeof body_4.timestamp == "undefined") body_4.timestamp = value_13.timestamp;
        var value_14 = "<template>" + "<templateid>" + number + "</templateid>" + "<name>" + body_4.name + "</name>" + "<category>" + body_4.category + "</category>" + "<severity>" + body_4.severity + "</severity>" + "<subject>" + body_4.subject + "</subject>" + "<message>" + body_4.message + "</message>" + "<timestamp>" + body_4.timestamp + "</timestamp>" + "</template>";
        var value_15 = director.onDataToUIWithTimeout(req_8.locals.deviceId, function (arg1_27) {
          if (arg1_27.data && arg1_27.data.template_modified && arg1_27.data.template_modified.template) {
            value_15({
              clear: true,
              removeListener: true
            });
            var template_3 = arg1_27.data.template_modified.template;
            enhanceTemplate(template_3, req_8.locals.deviceId);
            res_8.send(template_3);
          }
        }, function (arg1_28) {
          res_8.status(400).send({
            error: "Timeout Adding Push Notification Template"
          });
        }, 10000);
        director.sendDeviceCommandPromise(req_8.locals.deviceId, "MODIFY_TEMPLATE", {
          TEMPLATE_XML: {
            type: "XML",
            value: value_14
          }
        });
      }
    });
  });
  router.delete("/:templateId([0-9]+)", checkAgent, rh.requireAuth("/director"), function (req_9, res_9) {
    if (!Number.isInteger(Number(req_9.params.templateId))) {
      res_9.status(400).send({
        error: "must supply a template id"
      });
      return;
    }
    var number_2 = Number(req_9.params.templateId);
    Promise.resolve();
    helper_5(req_9.locals.deviceId).then(function (arg1_29) {
      var value_16 = sift({
        templateid: number_2
      }, arg1_29);
      if (value_16.length == 0) {
        return res_9.status(404).send({
          error: "no such template"
        });
      }
      var value_17 = director.onDataToUIWithTimeout(req_9.locals.deviceId, function (arg1_30) {
        if (arg1_30.data && arg1_30.data.template_deleted && arg1_30.data.template_deleted.templateid == number_2) {
          value_17({
            clear: true,
            removeListener: true
          });
          res_9.send({});
        }
      }, function (arg1_31) {
        res_9.status(400).send({
          error: "Timeout Adding Push Notification Template"
        });
      }, 10000);
      director.sendDeviceCommandPromise(req_9.locals.deviceId, "DELETE_TEMPLATE", {
        TEMPLATE_ID: {
          type: "INT",
          value: number_2
        }
      });
    }).timeout(15000).catch(Promise.TimeoutError, function () {
      res_9.send({
        error: "Timeout attempting to delete template."
      });
    });
  });
}
