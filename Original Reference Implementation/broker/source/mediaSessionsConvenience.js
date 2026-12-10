// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var http = require("http");
var sift = require("sift");
var Path = require("path");
var url = require("url");
var Promise = require("bluebird");
var fs = Promise.promisifyAll(require("fs-extra"));
var dsdc;
var dsc;
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var updateService = null;
var itemsRoutes = null;
var dashboardConvenience;
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  dashboardConvenience = require("./dashboardConvenience.js");
  setupRoutes();
  return router;
};
function cleanupSessions(arg1) {
  if (arg1 == "") arg1 = [];
  if (!Array.isArray(arg1)) arg1 = [arg1];
  _.each(arg1, function (arg1_2) {
    if (arg1_2.roomids) arg1_2.roomids = String(arg1_2.roomids).split(/,/).map(function (arg1_3) {
      return parseInt(arg1_3);
    }); else arg1_2.roomids = [];
  });
  return arg1;
}
var getSessions = exports.getSessions = function () {
  return director.sendManagerCommand({
    manager_command: "SendToMediaSessionManager",
    command: "GET_SESSIONS",
    Params: {},
    async: false
  }).then(function (arg1_4) {
    var mediasessions_2 = rh.parser.toJson(arg1_4, {
      sanitize: false,
      object: true,
      coerce: true
    }).c4soap.mediasessions;
    if (mediasessions_2.mediasession) mediasessions_2 = mediasessions_2.mediasession;
    mediasessions_2 = cleanupSessions(mediasessions_2);
    return Promise.resolve(mediasessions_2);
  });
};
function getSessionRooms(arg1_5) {
  return director.sendManagerCommand({
    manager_command: "SendToMediaSessionManager",
    command: "GET_SESSION_ROOMS",
    params: {
      SESSION_ID: Number(arg1_5)
    },
    async: false
  }).then(function (arg1_6) {
    var c4soap_2 = rh.parser.toJson(arg1_6, {
      sanitize: false,
      object: true,
      coerce: true
    }).c4soap;
    if (typeof c4soap_2.rooms == "undefined") return Promise.reject({
      message: JSON.stringify(c4soap_2)
    }); else {
      if (c4soap_2.rooms == "") c4soap_2 = []; else c4soap_2 = c4soap_2.rooms;
    }
    if (c4soap_2.room) c4soap_2 = c4soap_2.room;
    return Promise.resolve(c4soap_2);
  });
}
function currentSessions(req, arg2, arg3) {
  if (!req.locals) req.locals = {};
  var value = false;
  if (req.query.STATUS) value = true;
  var value_2 = false;
  if (req.query.ART) {
    value_2 = true;
  }
  getSessions().then(function (sessionsArg) {
    if (!value) {
      req.locals.sessions = sessionsArg;
      arg3();
    }
  }).catch(function (error_2) {
    arg3();
  });
}
function filterBySessionId(arg1_7, arg2_2) {
  if (!arg2_2) return arg1_7;
  if (!Array.isArray(arg1_7)) arg1_7 = [arg1_7];
  if (arg1_7.length == 0) return;
  return sift({
    sessionid: Number(arg2_2)
  }, arg1_7)[0];
}
function reqMediaSession(req_2, res, arg3_2) {
  var SUBSCRIPTIONCLIENT_2 = req_2.query.SUBSCRIPTIONCLIENT;
  var value_3 = req_2.locals.fl || [];
  var q_2 = req_2.locals.q;
  function helper(arg1_8) {
    if (Array.isArray(arg1_8)) {
      if (q_2) arg1_8 = sift(q_2, arg1_8);
      arg1_8 = _.compact(arg1_8);
      if (value_3 && Array.isArray(value_3) && value_3.length > 0) arg1_8 = rh.filterItems(arg1_8, value_3, false);
      return arg1_8;
    } else {
      return helper([arg1_8])[0];
    }
  }
  if (SUBSCRIPTIONCLIENT_2) {
    var subscription = ev.addSubscription({
      route: req_2.path,
      url: req_2.originalUrl
    });
    var subscriptionId_2 = subscription.initSubscription(req_2);
    subscription.addEvent({
      OnSystemEvent: "OnMediaSessionChanged"
    });
    subscription.addEvent({
      OnSystemEvent: "OnMediaSessionRemoved"
    });
    subscription.addEvent({
      OnSystemEvent: "OnMediaSessionVolumeLevelChanged"
    });
    subscription.addEvent({
      OnSystemEvent: "OnMediaSessionMediaInfoChanged"
    });
    subscription.on("OnSystemEvent", function (arg1_9) {
      if (arg3_2) {
        if (arg1_9.data && arg1_9.data.mediasession && arg1_9.data.mediasession.sessionid == Number(arg3_2)) {
          subscription.emitToClient(arg1_9);
        } else if (arg1_9.data && arg1_9.data.session_media_info && arg1_9.data.session_media_info.sessionid == Number(arg3_2)) {
          subscription.emitToClient(arg1_9);
        }
      } else {
        subscription.emitToClient(arg1_9);
      }
    });
    subscription.on("end", function () {});
    subscription.on("start", function () {
      subscription.emitToClient(helper(filterBySessionId(req_2.locals.sessions, arg3_2)));
    });
    subscription.init(SUBSCRIPTIONCLIENT_2);
    res.send({
      subscriptionId: subscriptionId_2
    });
  } else {
    var sessions_2 = req_2.locals.sessions;
    res.send(helper(filterBySessionId(sessions_2, arg3_2)));
  }
}
exports.getDashboard = function (arg1_10, arg2_3) {
  return new Promise(function (resolve_2, reject_2) {
    var value_4 = director.ItemTableIndexedByDevice[arg1_10];
    var value_5 = (((value_4.capabilities || ({})).UI || ({})).Dashboard || ({})).Dashboard || ({});
    if (value_4.proxy == "media_service") {
      var value_6 = director.onDataToUIWithTimeout(value_4.id, function (arg1_11) {
        if (arg1_11.iddevice != value_4.id) return;
        var value_7 = (arg1_11.data || ({})).EVENT || ({});
        if (value_7.NAVID == "broker" && value_7.NAME == "DashboardChanged") {
          resolve_2((value_7.ARGS || ({})).Items);
        }
        value_6({
          clear: true,
          removeListener: true
        });
      }, function (arg1_12) {
        reject_2({
          error: "Error getting msp dashboard (" + arg1_12.message + ")"
        });
      }, 10000);
      return director.sendDeviceCommandPromise(value_4.id, "GetDashboard", {
        NAVID: "broker",
        ROOMID: arg2_3
      }, true).then(function (arg1_13) {
        console.log("sent dashboard query");
      });
    }
  });
};
function fromBase64(arg1_14) {
  var value_8;
  value_8 = new Buffer(arg1_14, "base64");
  return value_8;
}
exports.enhanceMediaProxyData = function (arg1_15, arg2_4) {
  var mediainfo_2 = arg1_15.mediainfo;
  if (mediainfo_2.enhanced) return Promise.resolve();
  mediainfo_2.enhanced = true;
  var medSrcDev_2 = mediainfo_2.medSrcDev;
  var items = [Promise.resolve()];
  if (medSrcDev_2) {
    var value_9 = director.ItemTableIndexedByDevice[medSrcDev_2];
    if (mediainfo_2.img) {
      var value_10 = fromBase64(mediainfo_2.img).toString("ascii");
      var value_11 = url.parse(value_10);
      if (value_11 && value_11.protocol) {
        if (value_11.protocol.indexOf("http") == 0) {
          mediainfo_2.img = value_10;
        } else if (arg2_4 && value_11.protocol == "controller:") {
          var value_12 = filePM(Path.join("/images", value_11.pathname)).then(function (arg1_16) {
            mediainfo_2.img = arg1_16.fileData;
            return;
          });
          items.push(value_12);
        }
      }
    }
    if (value_9.proxy == "media_service") {
      var value_13 = exports.getDashboard(value_9.id, arg1_15.id).then(function (dashboardsArg) {
        mediainfo_2.dashboards = dashboardsArg;
        return mediainfo_2;
      });
      items.push(value_13);
    }
    return Promise.all(items);
  }
  return Promise.resolve();
};
function filePM(fileNameArg) {
  return new Promise(function (resolve_3, reject_3) {
    var value_14 = Path.join(config.get("mediaPath"), fileNameArg);
    fs.readFileAsync(value_14, {
      encoding: "base64"
    }).then(function (fileDataArg) {
      var value_15 = {};
      value_15.fileName = fileNameArg;
      value_15.fileData = fileDataArg;
      resolve_3(value_15);
    });
  });
}
exports.staticContentReq = function (req_3, res_2, arg3_3) {
  var value_16 = req_3.locals.fl || [];
  var value_17 = null;
  if (req_3.body && req_3.body.fileList) value_17 = req_3.body.fileList; else {
    try {
      value_17 = JSON.parse(req_3.query.FILELIST);
    } catch (error_3) {
      res_2.status(400).send({
        error: "Unable to parse filelist"
      });
    }
  }
  if (!Array.isArray(value_17)) {
    res_2.status(400).send({
      error: "Expected List of Files"
    });
    return;
  }
  Promise.map(value_17, function (arg1_17) {
    return filePM(arg1_17);
  }).then(function (arg1_18) {
    if (arg3_3) arg1_18 = sift(arg3_3, arg1_18);
    arg1_18 = _.compact(arg1_18);
    if (value_16 && Array.isArray(value_16) && value_16.length > 0) arg1_18 = rh.filterItems(arg1_18, value_16, false);
    res_2.send(arg1_18);
  }).catch(function (error_4) {
    res_2.status(400).send({
      error: error_4.message,
      stack: error_4.stack
    });
  });
};
function setupRoutes() {
  dashboardConvenience.registerDashboardTile({
    name: "ActiveMediaSessions",
    desc: "Active Media Sessions",
    params: {},
    handler: exports.sessionStatus
  });
  router.get("", currentSessions, rh.parseQ, rh.requireAuth("/director-readonly"), function (req_4, res_3) {
    reqMediaSession(req_4, res_3);
  });
  router.get("/html", rh.genericSubscription);
  router.get("/:sessionId([0-9]+)", currentSessions, rh.parseQ, rh.requireAuth("/director-readonly"), function (req_5, res_4) {
    reqMediaSession(req_5, res_4, req_5.params.sessionId);
  });
  router.get("/:sessionId([0-9]+)/html", rh.genericSubscription);
  router.get("/:sessionId([0-9]+)/rooms", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_6, res_5) {
    var value_18 = req_6.locals.fl || [];
    var q_3 = req_6.locals.q;
    getSessionRooms(req_6.params.sessionId).then(function (arg1_19) {
      function helper_4(arg1_20) {
        if (q_3) arg1_20 = sift(q_3, arg1_20);
        arg1_20 = _.compact(arg1_20);
        if (value_18 && Array.isArray(value_18) && value_18.length > 0) arg1_20 = rh.filterItems(arg1_20, value_18, false);
        return arg1_20;
      }
      res_5.send(helper_4(arg1_19));
    }).catch(function (error_5) {
      res_5.status(400).send({
        error: "Unable to retrieve room list: " + error_5.message
      });
    });
  });
  function helper_2(req_7, arg2_5, arg3_4) {
    if (!req_7.locals) {
      req_7.locals = {};
    }
    const number = Number(req_7.params.sessionId);
    req_7.locals.currentSession = req_7.locals.sessions.find(arg1_21 => arg1_21.sessionid === number);
    if (!req_7.locals.currentSession) {
      arg2_5.status(404).send({
        error: "session id not found"
      });
      return;
    }
    arg3_4();
  }
  function helper_3(arg1_22, arg2_6, arg3_5) {
    if (!arg1_22.locals) arg1_22.locals = {};
    var derefValue = rh.getDerefValue("body.rooms", arg1_22, true);
    if (_.isEmpty(derefValue)) derefValue = [];
    if (derefValue && !Array.isArray(derefValue)) derefValue = [derefValue];
    var value_19 = Promise.map(derefValue, function (arg1_23) {
      if (!arg1_23) {
        return Promise.reject(new Error("Must supply a room."));
      }
      var value_20 = director.ItemTableIndexedByDevice[arg1_23];
      if (value_20 && value_20.typeName != "room") {
        return Promise.reject(new Error("Device ID " + arg1_23 + " is not a room type"));
      }
      return Promise.resolve(arg1_23);
    }).then(function (arg1_24) {
      var value_21 = arg1_24.join(",");
      logger.info("Rooms:", value_21);
      arg1_22.locals.roomList = value_21;
      arg3_5();
    }).catch(function (error_6) {
      arg2_6.status(400).send({
        error: error_6.message
      });
    });
  }
  router.post("/:sessionId([0-9]+)", currentSessions, helper_2, helper_3, rh.requireAuth("/director-readonly"), function (req_8, res_6) {
    var roomList_2 = req_8.locals.roomList;
    if (roomList_2 == "") {
      res_6.status(400).send({
        error: "must specify rooms list"
      });
      return;
    }
    var value_22 = rh.onWithTimeout(director, "OnMediaSessionChanged", function (arg1_25) {
      var derefValue_2 = rh.getDerefValue("data.mediasession", arg1_25, false);
      if (derefValue_2.sessionid == Number(req_8.params.sessionId)) {
        var value_23 = roomList_2.split(",");
        let value_26 = 0;
        for (var value_24 = 0; value_24 < value_23.length; value_24++) {
          var value_25 = value_23[value_24];
          if (String(derefValue_2.roomids).indexOf(value_25) != -1) value_26++;
        }
        if (value_26 == value_23.length) {
          value_22({
            clear: true,
            removeListener: true
          });
          res_6.send(cleanupSessions(derefValue_2)[0]);
        }
      }
    }, function (arg1_26) {
      res_6.status(400).send({
        error: "Error adding rooms to media session. (" + arg1_26 + ")"
      });
    }, 20000);
    director.sendManagerCommand({
      manager_command: "SendToMediaSessionManager",
      command: "ADD_ROOMS",
      params: {
        SESSION_ID: req_8.params.sessionId,
        ROOM_IDS: roomList_2
      },
      async: false
    }).then(function (arg1_27) {}).catch(function (error_7) {
      res_6.status(400).send({
        error: error_7.message
      });
    });
  });
  var items_2 = ["GET_SESSIONS", "GET_SESSION", "GET_SESSION_ROOMS", "ADD_ROOMS", "REMOVE_ROOMS", "ALL_SESSIONS_OFF", "SESSION_OFF", "HAS_DISCRETE_VOL", "PULSE_VOL_UP", "PULSE_VOL_DOWN", "BEGIN_VOL_SLIDER", "END_VOL_SLIDER", "SET_VOL_LEVEL", "GET_VOL_LEVEL", "HAS_DISCRETE_MUTE", "GET_MUTE_STATE", "SET_MUTE_STATE", "TOGGLE_MUTE_STATE"];
  router.get("/:sessionId([0-9]+)/commands", currentSessions, helper_2, helper_3, rh.requireAuth("/director-readonly"), function (req_9, res_7) {
    res_7.send(items_2);
  });
  router.post("/:sessionId([0-9]+)/commands", currentSessions, helper_2, helper_3, rh.requireAuth("/director-readonly"), function (req_10, res_8) {
    var derefValue_3 = rh.getDerefValue("body.command", req_10, false);
    if (_.isEmpty(derefValue_3)) {
      res_8.status(400).send({
        error: "must specify a command to send to media sessions manager"
      });
      return;
    }
    var derefValue_4 = rh.getDerefValue("body.params", req_10, false);
    if (_.isEmpty(derefValue_4)) {
      derefValue_4 = rh.getDerefValue("body.tParams", req_10, false);
      if (_.isEmpty(derefValue_4)) {
        derefValue_4 = {};
      }
    }
    derefValue_4.SESSION_ID = Number(req_10.params.sessionId);
    director.sendManagerCommand({
      manager_command: "SendToMediaSessionManager",
      command: derefValue_3,
      params: derefValue_4,
      async: false
    }).then(function (arg1_28) {
      var c4soap_3 = rh.parser.toJson(arg1_28, {
        sanitize: false,
        object: true,
        coerce: true
      }).c4soap;
      delete c4soap_3.name;
      delete c4soap_3.seq;
      delete c4soap_3.result;
      res_8.send(c4soap_3);
    }).catch(function (error_8) {
      res_8.status(400).send({
        error: error_8.message
      });
    });
  });
  router.delete("/", rh.requireAuth("/director-readonly"), function (req_11, res_9) {
    director.sendManagerCommand({
      manager_command: "SendToMediaSessionManager",
      command: "ALL_SESSIONS_OFF",
      params: {},
      async: false
    }).then(function (arg1_29) {
      res_9.send({});
    }).catch(function (error_9) {
      res_9.status(400).send({
        error: error_9.message
      });
    });
  });
  const callback = (arg1_30, arg2_7) => {
    try {
      return !arg2_7.length || _.isEqual(arg1_30.sort(), arg2_7.sort());
    } catch (error_10) {
      throw error_10;
    }
  };
  const callback_2 = (req_12, res_10) => {
    logger.info("Turning off whole session.");
    const value_27 = rh.onWithTimeout(director, "OnMediaSessionRemoved", arg1_31 => {
      const derefValue_5 = rh.getDerefValue("data.mediasession", arg1_31, false);
      if (derefValue_5.sessionid === Number(req_12.params.sessionId)) {
        value_27({
          clear: true,
          removeListener: true
        });
        res_10.send({});
      }
    }, arg1_32 => {
      res_10.status(400).send({
        error: "Error removing rooms from media session. " + arg1_32
      });
    }, 20000);
    const value_28 = {
      manager_command: "SendToMediaSessionManager",
      command: "SESSION_OFF",
      params: {
        SESSION_ID: req_12.params.sessionId
      },
      async: false
    };
    director.sendManagerCommand(value_28).then(arg1_33 => {
      logger.info("Session turned off successfuly.");
    }).catch(error_11 => {
      res_10.status(400).send({
        error: error_11.message
      });
    });
  };
  const callback_3 = (req_13, res_11) => {
    const roomList_3 = req_13.locals.roomList;
    const value_29 = rh.onWithTimeout(director, "OnMediaSessionChanged", arg1_34 => {
      const derefValue_6 = rh.getDerefValue("data.mediasession", arg1_34, false);
      if (derefValue_6.sessionid === Number(req_13.params.sessionId)) {
        const value_31 = roomList_3.split(",");
        let value_32 = 0;
        for (let value_33 = 0; value_33 < value_31.length; value_33++) {
          const value_34 = value_31[value_33];
          if (String(derefValue_6.roomids).indexOf(value_34) != -1) {
            value_32++;
          }
        }
        if (value_32 === 0) {
          value_29({
            clear: true,
            removeListener: true
          });
          res_11.send(cleanupSessions(derefValue_6)[0]);
        }
      }
    }, arg1_35 => {
      res_11.status(400).send({
        error: "Error removing rooms from media session. " + arg1_35
      });
    }, 20000);
    const value_30 = {
      manager_command: "SendToMediaSessionManager",
      command: "REMOVE_ROOMS",
      params: {
        SESSION_ID: req_13.params.sessionId,
        ROOM_IDS: roomList_3
      },
      async: false
    };
    director.sendManagerCommand(value_30).then(arg1_36 => {
      logger.info("Rooms removed from session successfuly.");
    }).catch(error_12 => {
      res_11.status(400).send({
        error: error_12.message
      });
    });
  };
  const callback_4 = (arg1_37, arg2_8) => {
    return arg2_8.find(arg1_38 => !arg1_37.includes(arg1_38));
  };
  router.delete("/:sessionId([0-9]+)", currentSessions, helper_2, helper_3, rh.requireAuth("/director-readonly"), function (req_14, res_12) {
    try {
      const derefValue_7 = rh.getDerefValue("body.rooms", req_14, true);
      const value_35 = callback_4(req_14.locals.currentSession.roomids, derefValue_7);
      if (value_35) {
        return res_12.status(400).send({
          error: "Session is not active in room " + value_35
        });
      }
      if (callback(req_14.locals.currentSession.roomids, derefValue_7)) {
        callback_2(req_14, res_12);
      } else {
        callback_3(req_14, res_12);
      }
    } catch (error_13) {
      res_12.status(500).send({
        error: error_13.message
      });
    }
  });
  router.get("/mediacontent", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_15, res_13) {
    exports.staticContentReq(req_15, res_13, req_15.locals.q);
  });
  router.put("/mediacontent", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_16, res_14) {
    exports.staticContentReq(req_16, res_14, req_16.locals.q);
  });
  router.get("/mediaContent/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
}
