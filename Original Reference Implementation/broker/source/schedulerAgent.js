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
function checkDeviceId(arg1, arg2, arg3) {
  var value_2 = sift({
    name: "Scheduler",
    type: 9
  }, director.ItemTable)[0];
  if (!arg1.locals) arg1.locals = {};
  if (value_2) arg1.locals.projItem = value_2;
  arg1.locals.deviceId = value_2.id;
  if (typeof arg3 == "function") arg3();
}
function enhanceEvent(arg1_2, deviceIdArg, arg3_2, arg4) {
  arg1_2.deviceId = deviceIdArg;
  arg1_2.eventId = arg1_2.eventid;
  delete arg1_2.eventid;
  arg1_2.display = arg1_2.description;
  delete arg1_2.description;
  arg1_2.creatorId = arg1_2.creatorid;
  delete arg1_2.creatorid;
  arg1_2.creatorState = arg1_2.creatorstate;
  delete arg1_2.creatorstate;
  arg1_2.buttonBindingId = arg1_2.buttonbindingid;
  delete arg1_2.buttonbindingid;
  return ph.getCodeItems(arg1_2.deviceId, arg1_2.eventId, arg3_2, arg4).then(function (arg1_3) {
    if (arg1_3) {
      arg1_2.enabled = arg1_3.enabled;
      arg1_2.codeItems = arg1_3.codeItems;
    }
    return arg1_2;
  });
}
function enhanceEvents(arg1_4, arg2_2) {
  return Promise.all([ph.getCodeItemCache(), ph.getCommandCache()]).spread(function (arg1_5, arg2_3) {
    return Promise.each(arg1_4, function (arg1_6) {
      return enhanceEvent(arg1_6, arg2_2, arg1_5, arg2_3);
    });
  });
}
function getEvent(arg1_7) {
  if (director.directorVersion[0] == "2") {
    return director.sendDeviceCommandPromise(100100, "GET_EVENT", {
      EVENT_ID: arg1_7
    }).then(function (arg1_8) {
      var value_3 = rh.trimResponseXMLArray(arg1_8, "event");
      return value_3;
    });
  } else {
    return director.sendDeviceCommandPromise(100100, "GET_ENTRY", {
      EVENT_ID: arg1_7
    }).then(function (arg1_9) {
      var value_4 = rh.trimResponseXMLArray(arg1_9, "entry");
      return value_4;
    });
  }
}
function getAllEvents() {
  if (director.directorVersion[0] == "2") {
    return director.sendDeviceCommandPromise(100100, "GET_ALL_EVENTS", {}).then(function (arg1_10) {
      var value_5 = rh.trimResponseXMLArray(arg1_10, "events", "event");
      return Promise.resolve(value_5);
    });
  } else {
    return director.sendDeviceCommandPromise(100100, "GET_ALL_ENTRIES", {}).then(function (arg1_11) {
      var value_6 = rh.trimResponseXMLArray(arg1_11, "entries", "entry");
      return Promise.resolve(value_6);
    });
  }
}
function getSchedulesReq(req, res) {
  var q_2 = req.locals.q;
  var value_7 = req.locals.fl || [];
  var value_8;
  if (req.params.eventId) value_8 = Number(req.params.eventId);
  var optionalParam = rh.getOptionalParam(req.query, "TAG", "string");
  if (optionalParam) q_2 = rh.combineQand(q_2, {
    "codeitems.creatorstate": new RegExp(optionalParam)
  });
  var value_9 = sift({
    name: "Scheduler",
    type: 9
  }, director.ItemTable)[0];
  var callback = function () {
    var value_11;
    if (typeof value_8 != "undefined") value_11 = getEvent(value_8).then(function (arg1_12) {
      if (arg1_12) return [arg1_12]; else return;
    }); else value_11 = getAllEvents();
    return value_11.then(function (arg1_13) {
      if (arg1_13) return enhanceEvents(arg1_13, req.locals.deviceId); else return [];
    }).then(function (arg1_14) {
      if (q_2) arg1_14 = sift(q_2, arg1_14);
      arg1_14 = _.compact(arg1_14);
      if (value_7 && Array.isArray(value_7) && value_7.length > 0) arg1_14 = rh.filterItems(arg1_14, value_7);
      if (typeof value_8 == "undefined") return arg1_14; else {
        arg1_14 = arg1_14[0];
        if (!arg1_14) return Promise.reject(new Error("Event not found."));
        return arg1_14;
      }
    });
  };
  var value_10 = null;
  var SUBSCRIPTIONCLIENT_2 = req.query.SUBSCRIPTIONCLIENT;
  if (SUBSCRIPTIONCLIENT_2) {
    function helper() {
      ph.getCodeItemCache().then(callback).then(function (arg1_15) {
        items = JSON.parse(JSON.stringify(arg1_15));
        value_10.emitToClient(items);
      }).catch(function (error_2) {
        if (error_2.message == "Event not found.") value_10.emitToClient({
          status: "deleted"
        }); else value_10.emitToClient({
          status: error_2.message
        });
      });
    }
    var items = [];
    value_10 = ev.addSubscription({
      route: req.path,
      url: req.originalUrl
    });
    var subscriptionId_2 = value_10.initSubscription(req);
    value_10.addEvent("bCodeItemsUpdated");
    value_10.addEvent({
      kind: "OnDataToUI",
      id: Number(value_9.id)
    });
    value_10.on("OnDataToUI", function (arg1_16) {
      if (arg1_16.data) {
        if (director.directorVersion[0] == "2") {
          if (arg1_16.data.event_modified || arg1_16.data.event_added || arg1_16.data.event_deleted) {
            helper();
          }
        } else {
          if (arg1_16.data.entry_modified || arg1_16.data.entry_added || arg1_16.data.entry_deleted) {
            helper();
          }
        }
      }
    });
    value_10.on("bCodeItemsUpdated", function (arg1_17) {
      if (arg1_17 && arg1_17.id == value_9.id) {
        helper();
      }
      if (!arg1_17) helper();
    });
    value_10.on("end", function () {});
    value_10.on("start", function () {
      callback().then(function (arg1_18) {
        items = JSON.parse(JSON.stringify(arg1_18));
        value_10.emitToClient(items);
      }).catch(function (error_3) {
        if (error_3.message == "Event not found.") value_10.emitToClient({
          status: "not found"
        }); else value_10.emitToClient({
          status: error_3.message
        });
      });
    });
    value_10.init(SUBSCRIPTIONCLIENT_2);
    res.send({
      subscriptionId: subscriptionId_2
    });
  } else {
    callback().then(function (arg1_19) {
      res.send(arg1_19);
    }).catch(function (error_4) {
      if (error_4.message == "Event not found.") res.status(404).end(); else res.status(400).send({
        error: error_4.message
      });
    });
  }
}
function setupRoutes() {
  itemsRoutes.addEventManagerAgentRoutes(router, checkDeviceId, "");
  router.get("", rh.requireAuth("/director-readonly"), rh.parseQ, checkDeviceId, getSchedulesReq);
  router.get("/html", rh.requireAuth("/director-readonly"), rh.parseQ, checkDeviceId, rh.genericSubscription);
  router.get("/:eventId([0-9]+)", rh.requireAuth("/director-readonly"), rh.parseQ, checkDeviceId, getSchedulesReq);
  router.get("/:eventId([0-9]+)/html", rh.requireAuth("/director-readonly"), rh.parseQ, checkDeviceId, rh.genericSubscription);
  router.post("", rh.requireAuth("/director"), checkDeviceId, function (req_2, res_2) {
    var body_2 = req_2.body;
    if (!Array.isArray(body_2)) body_2 = [body_2];
    if (body_2.length > 1) {
      return res_2.status(400).send({
        error: "Only add a single schedule event"
      });
    }
    var items_2 = ["command", "conditional", "loop", "BREAK", "DELAY", "RETURN"];
    var items_3 = ["command", "conditional", "loop", "command", "command", "command"];
    var value_12 = null;
    _.each(items_2, function (arg1_20, arg2_4) {
      if (typeof body_2[0][arg1_20] != "undefined") {
        var value_13 = body_2[0][arg1_20];
        var value_14 = director.ItemTableIndexedByDevice[value_13.deviceId];
        if (!value_14) return res_2.status(404).send({
          error: "item for codeItem not found"
        });
      }
    });
    getAllEvents().then(function (arg1_21) {
      var value_15 = false;
      var value_16;
      _.each(arg1_21, function (arg1_22) {
        _.each(body_2, function (arg1_23) {
          if (arg1_22.eventid == arg1_23.eventid) {
            value_15 = true;
            value_16 = arg1_22.eventid;
          }
          if (arg1_22.description == arg1_23.description) {
            value_15 = true;
            value_16 = arg1_22.eventid;
          }
        });
      });
      if (value_15 == false) helper_3(body_2[0]).then(function (arg1_24) {
        value_12 = arg1_24.eventid;
        var value_17 = Promise.resolve();
        _.each(items_2, function (arg1_25, arg2_5) {
          if (typeof body_2[0][arg1_25] != "undefined") {
            value_17 = ph.addCodeItem(req_2.locals.deviceId, Number(arg1_24.eventid), body_2[0][arg1_25], items_3[arg2_5]);
          }
        });
        return value_17.then(function (arg1_26) {
          return getEvent(arg1_24.eventid);
        }).then(function (arg1_27) {
          return Promise.all([ph.getCodeItemCache(), ph.getCommandCache()]).spread(function (arg1_28, arg2_6) {
            return enhanceEvent(arg1_27, req_2.locals.deviceId, arg1_28, arg2_6);
          });
        }).then(function (arg1_29) {
          res_2.send(arg1_29);
        });
      }).catch(function (error_5) {
        if (value_12 != null) {
          logger.info("Error adding codeItem to created event.  Removing event.");
          director.sendDeviceCommand(100100, "DELETE_ENTRY", {
            EVENT_ID: {
              type: "INT",
              value: value_12
            }
          }, function () {
            res_2.status(400).send({
              error: error_5.message
            });
          });
        } else {
          res_2.status(400).send({
            error: error_5.message
          });
        }
      }); else res_2.status(400).send({
        error: "Attempt to overwrite eventid " + value_16
      });
    });
  });
  router.post("/:eventId", rh.requireAuth("/director"), checkDeviceId, function (req_3, res_3) {
    var body_3 = req_3.body;
    if (!Array.isArray(body_3)) body_3 = [body_3];
    if (body_3[0] && typeof body_3[0].eventid == "undefined") body_3[0].eventid = Number(req_3.params.eventId);
    getAllEvents().then(function (arg1_30) {
      var value_18 = false;
      var value_19;
      _.each(body_3, function (arg1_31) {
        value_19 = arg1_31.eventid;
        _.each(arg1_30, function (arg1_32) {
          if (arg1_32.eventid == arg1_31.eventid) {
            value_18 = true;
            value_19 = arg1_31.eventid;
          }
          if (arg1_32.description == arg1_31.description) {
            value_18 = true;
            value_19 = arg1_31.eventid;
          }
        });
      });
      if (value_18 == true) helper_3(body_3[0]).then(function (arg1_33) {
        getEvent(arg1_33.eventid).then(function (arg1_34) {
          return Promise.all([ph.getCodeItemCache(), ph.getCommandCache()]).spread(function (arg1_35, arg2_7) {
            return enhanceEvent(arg1_34, req_3.locals.deviceId, arg1_35, arg2_7);
          });
        }).then(function (arg1_36) {
          res_3.send(arg1_36);
        });
      }).catch(function (error_6) {
        res_3.status(400).send(error_6);
      }); else res_3.status(400).send({
        error: "Attempt to modify nonexistant eventid " + value_19
      });
    });
  });
  function helper_2(arg1_37) {
    if (typeof arg1_37 == "undefined") return ""; else return arg1_37;
  }
  function helper_3(arg1_38) {
    var value_20;
    if (typeof arg1_38.eventid == "undefined") arg1_38.eventid = 0;
    if (director.directorVersion[0] == "2") {
      if (arg1_38.eventid == 0) value_20 = "ADD_EVENT"; else value_20 = "MODIFY_EVENT";
    } else {
      if (arg1_38.eventid == 0) value_20 = "ADD_ENTRY"; else value_20 = "MODIFY_ENTRY";
    }
    if (!arg1_38.repeat) arg1_38.repeat = {};
    if (!arg1_38.start) arg1_38.start = {};
    if (!arg1_38.start.start_date) arg1_38.start.start_date = {};
    if (!arg1_38.repeat.end_date) arg1_38.repeat.end_date = {};
    if (!arg1_38.display) arg1_38.display = arg1_38.description;
    arg1_38.creatorState = JSON.stringify(arg1_38);
    var value_21;
    if (director.directorVersion[0] == "2") {
      value_21 = "<event><eventid>" + arg1_38.eventid + "</eventid>" + "<creatorstate>" + helper_2(arg1_38.creatorState) + "</creatorstate>" + "<creatorid>" + helper_2(arg1_38.creatorId) + "</creatorid>" + "<description>" + arg1_38.display + "</description>" + "<start><offset>" + helper_2(arg1_38.start.offset) + "</offset>" + "<offset_minutes>" + helper_2(arg1_38.start.offset_minutes) + "</offset_minutes>" + "<randomize>" + helper_2(arg1_38.start.randomize) + "</randomize>" + "<start_date>" + "<start_day>" + helper_2(arg1_38.start.start_date.start_day) + "</start_day>" + "<start_month>" + helper_2(arg1_38.start.start_date.start_month) + "</start_month>" + "<start_year>" + helper_2(arg1_38.start.start_date.start_year) + "</start_year>" + "<start_period>" + helper_2(arg1_38.start.start_date.start_period) + "</start_period>" + "<start_weekday>" + helper_2(arg1_38.start.start_date.start_weekday) + "</start_weekday>" + "</start_date>" + "</start>" + "<repeat>" + "<frequency>" + helper_2(arg1_38.repeat.frequency) + "</frequency>" + "<rate>" + helper_2(arg1_38.repeat.rate) + "</rate>" + "<daymask>" + helper_2(arg1_38.repeat.daymask) + "</daymask>";
    } else {
      var value_22 = helper_2(arg1_38.enabled);
      if (typeof value_22 == "string") value_22 = "True"; else {
        if (value_22) value_22 = "True"; else value_22 = "False";
      }
      value_21 = "<entry><eventid>" + arg1_38.eventid + "</eventid>" + "<creatorstate>" + helper_2(arg1_38.creatorState) + "</creatorstate>" + "<creatorid>" + helper_2(arg1_38.creatorId) + "</creatorid>" + "<description>" + arg1_38.display + "</description>" + "<enabled>" + value_22 + "</enabled>" + "<start><offset>" + helper_2(arg1_38.start.offset) + "</offset>" + "<offset_minutes>" + helper_2(arg1_38.start.offset_minutes) + "</offset_minutes>" + "<randomize>" + helper_2(arg1_38.start.randomize) + "</randomize>" + "<start_date>" + "<start_day>" + helper_2(arg1_38.start.start_date.start_day) + "</start_day>" + "<start_month>" + helper_2(arg1_38.start.start_date.start_month) + "</start_month>" + "<start_year>" + helper_2(arg1_38.start.start_date.start_year) + "</start_year>" + "<start_period>" + helper_2(arg1_38.start.start_date.start_period) + "</start_period>" + "<start_weekday>" + helper_2(arg1_38.start.start_date.start_weekday) + "</start_weekday>" + "</start_date>" + "</start>" + "<repeat>" + "<frequency>" + helper_2(arg1_38.repeat.frequency) + "</frequency>" + "<rate>" + helper_2(arg1_38.repeat.rate) + "</rate>" + "<daymask>" + helper_2(arg1_38.repeat.daymask) + "</daymask>";
    }
    if (typeof arg1_38.repeat.end_date.end_day != "undefined") {
      value_21 += "<end_date>" + "<end_month>" + arg1_38.repeat.end_date.end_month + "</end_month>" + "<end_day>" + arg1_38.repeat.end_date.end_day + "</end_day>" + "<end_year>" + arg1_38.repeat.end_date.end_year + "</end_year>" + "</end_date>";
    }
    if (director.directorVersion[0] == "2") {
      value_21 += "</repeat></event>";
    } else {
      value_21 += "</repeat></entry>";
    }
    logger.info("Adding/modifying scheduled event: ", value_21);
    return new Promise(function (resolve_2, reject_2) {
      if (director.directorVersion[0] == "2") {
        var value_23 = director.onDataToUIWithTimeout(100100, function (arg1_39) {
          if (value_20 == "ADD_EVENT" && arg1_39.data && arg1_39.data.event_added && arg1_39.data.event_added.event) {
            value_23({
              clear: true,
              removeListener: true
            });
            resolve_2(arg1_39.data.event_added.event);
          }
          if (value_20 == "MODIFY_EVENT" && arg1_39.data && arg1_39.data.event_modified && arg1_39.data.event_modified.event) {
            value_23({
              clear: true,
              removeListener: true
            });
            resolve_2(arg1_39.data.event_modified.event);
          }
        }, function (arg1_40) {
          if (value_20 == "MODIFY_EVENT") reject_2({
            error: "Timeout Modifying Scheduled Event"
          }); else reject_2({
            error: "Timeout Adding Scheduled Event"
          });
        }, 10000);
        director.sendDeviceCommandPromise(100100, value_20, {
          EVENT_XML: {
            type: "XML",
            value: value_21
          }
        });
      } else {
        var value_23 = director.onDataToUIWithTimeout(100100, function (arg1_41) {
          if (value_20 == "ADD_ENTRY" && arg1_41.data && arg1_41.data.entry_added && arg1_41.data.entry_added.entry) {
            value_23({
              clear: true,
              removeListener: true
            });
            resolve_2(arg1_41.data.entry_added.entry);
          }
          if (value_20 == "MODIFY_ENTRY" && arg1_41.data && arg1_41.data.entry_modified && arg1_41.data.entry_modified.entry) {
            value_23({
              clear: true,
              removeListener: true
            });
            resolve_2(arg1_41.data.entry_modified.entry);
          }
        }, function (arg1_42) {
          if (value_20 == "MODIFY_ENTRY") reject_2({
            error: "Timeout Modifying Scheduled Event"
          }); else reject_2({
            error: "Timeout Adding Scheduled Event"
          });
        }, 10000);
        director.sendDeviceCommandPromise(100100, value_20, {
          ENTRY_XML: {
            type: "XML",
            value: value_21
          }
        });
      }
    });
  }
  router.delete("/:eventId", rh.requireAuth("/director"), function (req_4, res_4) {
    var eventId_2 = req_4.params.eventId;
    if (typeof eventId_2 == "undefined") {
      res_4.status(400).send({
        error: "must supply an event id"
      });
      return;
    }
    if (director.directorVersion[0] == "2") {
      director.sendDeviceCommand(100100, "DELETE_EVENT", {
        EVENT_ID: {
          type: "INT",
          value: eventId_2
        }
      }, function (arg1_43, arg2_8) {
        res_4.send({});
      });
    } else {
      director.sendDeviceCommand(100100, "DELETE_ENTRY", {
        EVENT_ID: {
          type: "INT",
          value: eventId_2
        }
      }, function (arg1_44, arg2_9) {
        res_4.send({});
      });
    }
  });
  function helper_4(arg1_45, arg2_10, arg3_3) {
    itemsRoutes.getCommandParameters(arg1_45, arg2_10, arg3_3);
  }
}
