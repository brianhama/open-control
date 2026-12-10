// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var _ = require("lodash");
var Promise = require("bluebird");
var server = require("socket.io");
var io = null;
var logger = require("./logger");
const ph = require("./programmingHelper");
const wsConvenience = require("./wsConvenience.js");
var config = require("./config");
var util = require("util");
var crypto = require("crypto");
var zlib = require("zlib");
var EventEmitter = require("events").EventEmitter;
var stats = require("./stats");
var url = require("url");
var SubscriptionList;
var Clients = null;
function initSubscriptionIDNonce(arg1) {
  return crypto.randomBytes(10).readUInt16BE() * 1000;
}
var SubscriptionIdNonce = initSubscriptionIDNonce();
var ClientsObject = function () {
  var value = this, value_2, value_3;
  value.uniqueId = value_2 = null;
  value.clients = value_3 = {};
  value.add = function (arg1_2) {
    var id_2 = arg1_2.client.id;
    value_3[id_2] = {
      id: id_2,
      socket: arg1_2
    };
    arg1_2.join(id_2);
  };
  value.remove = function (arg1_3) {
    _.each(value_3, function (arg1_4, arg2) {
      if (arg1_4.id == arg1_3) {
        if (arg1_4.socket && arg1_4.socket.leave) {
          arg1_4.socket.leave(arg2);
        }
        value_3[arg2] = undefined;
        delete value_3[arg2];
      }
    });
  };
  value.clientId = function (arg1_5) {
    if (typeof value_3[arg1_5] == "undefined") {
      return null;
    }
    return value_3[arg1_5].id;
  };
  value.clear = function () {
    _.each(value_3, function (arg1_6, arg2_2) {
      if (arg1_6.socket.leave) arg1_6.socket.leave(arg2_2);
    });
    value.clients = value_3 = {};
  };
};
var Subscription = function (arg1_7) {
  var value_4 = this;
  value_4.clientId = null;
  value_4.subscriptionEvents = [];
  value_4.subscriptionId = (SubscriptionIdNonce++).toString();
  value_4.eventCount = 0;
  value_4.startTime = new Date();
  value_4.clientIP = null;
  if (typeof arg1_7 != "undefined") {
    value_4.route = arg1_7.route;
    value_4.url = arg1_7.url;
  }
  value_4.emitMetricCount = 0;
  value_4.metricThrottled = _.throttle(function () {
    let value_5 = {
      url: value_4.route,
      count: value_4.emitMetricCount,
      clientip: value_4.clientIP,
      clientid: value_4.clientId
    };
    stats.sendJsonText("subscription_emit", JSON.stringify(value_5), "o");
    value_4.emitMetricCount = 0;
  }, 60 * 1000, {
    leading: false,
    trailing: true
  });
  function helper(arg1_8, arg2_3) {
    setImmediate(function () {
      value_4.emit(arg1_8, arg2_3);
    });
    value_4.emitMetricCount++;
    value_4.metricThrottled();
  }
  value_4.init = function (clientIdArg) {
    value_4.clientId = clientIdArg;
    if (SubscriptionList.subscriptions[value_4.subscriptionId]) {
      if (!SubscriptionList.subscriptionsByClientId[clientIdArg]) SubscriptionList.subscriptionsByClientId[clientIdArg] = [];
      SubscriptionList.subscriptionsByClientId[clientIdArg].push(value_4);
      try {
        var value_6 = Clients.clientId(value_4.clientId);
        if (!value_6) value_6 = Clients.clientId("/#" + value_4.clientId);
        if (value_6) {
          var request_2 = io.engine.clients[value_6].request;
          if (request_2) {
            value_4.clientIP = request_2.socket._peername.address;
            if (request_2.headers["x-real-ip"]) value_4.clientIP = request_2.headers["x-real-ip"];
          }
          value_4.clientId = value_6;
        } else {
          logger.warn("Received an init request from a client which has already disconnected.");
          value_4.end();
        }
      } catch (error_2) {
        logger.error("Aborted subscription", error_2.message);
        value_4.end();
      }
    } else {
      value_4.end();
    }
  };
  value_4.addEvent = function (arg1_9) {
    value_4.subscriptionEvents.push(arg1_9);
  };
  value_4.removeEvent = function (arg1_10) {
    let value_7 = value_4.subscriptionEvents.indexOf(arg1_10);
    if (value_7 != -1) {
      value_4.subscriptionEvents.splice(value_7, 1);
    }
  };
  value_4.start = function () {
    value_4.startTime = new Date();
    helper("start");
    let value_8 = {
      url: value_4.route,
      clientip: value_4.clientIP,
      clientid: value_4.clientId
    };
    stats.sendJsonText("subscription_start", JSON.stringify(value_8), "o");
  };
  value_4.sendMessage = function (arg1_11) {
    helper("message", arg1_11);
    let value_9 = {
      url: value_4.route,
      clientip: value_4.clientIP,
      clientid: value_4.clientId
    };
    stats.sendJsonText("subscription_sendMessage", JSON.stringify(value_9), "o");
  };
  value_4.end = function (arg1_12) {
    value_4.emit("end");
    value_4.subscriptionEvents = [];
    SubscriptionList.endBySubscriptionId(value_4.subscriptionId);
    let value_10 = {
      url: value_4.route,
      clientip: value_4.clientIP,
      clientid: value_4.clientId
    };
    stats.sendJsonText("subscription_end", JSON.stringify(value_10), "o");
    setImmediate(function () {
      try {
        if (arg1_12) arg1_12();
      } catch (error_3) {
        logger.info("Error calling end subscription callback: ", error_3.message);
      }
    });
  };
  value_4.processOnDataToUiEvent = function (arg1_13, arg2_4) {
    var length_2 = value_4.subscriptionEvents.length;
    for (var value_11 = 0; value_11 < length_2; value_11++) {
      var value_12 = value_4.subscriptionEvents[value_11];
      if (value_12.kind == "OnDataToUI") {
        if (value_12.hasOwnProperty("idDevMap") && (value_12.idDevMap[arg2_4] || value_12.idDevMap.any)) {
          helper("OnDataToUI", arg1_13);
        }
      }
    }
  };
  value_4.processOnDataToUiRawEvent = function (arg1_14, arg2_5) {
    var length_3 = value_4.subscriptionEvents.length;
    for (var value_13 = 0; value_13 < length_3; value_13++) {
      var value_14 = value_4.subscriptionEvents[value_13];
      if (value_14.kind == "OnDataToUIRaw") {
        if (value_14.hasOwnProperty("idDevMap") && (value_14.idDevMap[arg2_5] || value_14.idDevMap.any)) {
          helper("OnDataToUIRaw", {
            iddevice: arg2_5,
            xml: arg1_14
          });
        }
      }
    }
  };
  value_4.processOnSystemEvent = function (arg1_15) {
    var length_4 = value_4.subscriptionEvents.length;
    for (var value_15 = 0; value_15 < length_4; value_15++) {
      var value_16 = value_4.subscriptionEvents[value_15];
      if (value_16.hasOwnProperty("OnSystemEvent")) {
        if (value_16.OnSystemEvent == "OnAll") helper("OnSystemEvent", arg1_15); else {
          if (arg1_15.evtName == value_16.OnSystemEvent) helper("OnSystemEvent", arg1_15);
        }
      }
    }
  };
  value_4.processRaw = function (arg1_16, arg2_6) {
    var value_17 = value_4.subscriptionEvents.indexOf(arg1_16);
    if (value_17 != -1) {
      helper(arg1_16, arg2_6);
    }
  };
  value_4.initSubscription = function (req) {
    var originalUrl_2 = req.originalUrl;
    return value_4.subscriptionId;
  };
  value_4.initSubscriptionFromURL = function (arg1_17) {
    return value_4.subscriptionId;
  };
  value_4.emitToClient = function (arg1_18) {
    if (typeof arg1_18 == "undefined") {
      logger.debug("emitToClient: discarding empty message.");
      return;
    }
    Promise.try(function () {
      value_4.eventCount++;
      var value_18 = Clients.clientId(value_4.clientId);
      if (value_18) {
        if (value_4.middleware) {
          value_4.middleware(arg1_18, function (arg1_19) {
            if (arg1_19) io.sockets.in(value_18).emit(value_4.subscriptionId, arg1_19);
          });
        } else io.sockets.in(value_18).emit(value_4.subscriptionId, arg1_18);
      }
    }).catch(function (error_4) {
      logger.error("emitToClient ", error_4.message, "\n", error_4.stack);
    });
  };
};
util.inherits(Subscription, EventEmitter);
var SubscriptionListObject = function () {
  var value_19 = this;
  value_19.subscriptions = {};
  value_19.subscriptionsByClientId = {};
  value_19.changedMaps = {
    VariablesChanged: {},
    OnDataToUI: {},
    OnDataToUIRaw: {}
  };
  value_19.addToChangedMap = function (arg1_20, arg2_7, arg3) {
    if (!value_19.changedMaps[arg1_20]) value_19.changedMaps[arg1_20] = {};
    var value_20 = value_19.changedMaps[arg1_20];
    _.each(arg2_7, function (arg1_21, arg2_8) {
      var arg2_8_2 = arg2_8;
      if (typeof value_20[arg2_8_2] == "undefined") value_20[arg2_8_2] = [];
      var value_21 = value_20[arg2_8_2];
      if (value_21.indexOf(arg3) == -1) value_21.push(arg3);
    });
  };
  value_19.removeEntriesFromChangedMap = function (arg1_22, arg2_9, arg3_2) {
    var value_22 = value_19.changedMaps[arg2_9];
    if (Array.isArray(value_22)) {
      var value_23 = value_22[arg3_2];
      var value_24 = value_23.indexOf(arg1_22);
      if (value_24 != -1) value_23.splice(value_24, 1);
    }
  };
  value_19.removeFromChangedMaps = function (arg1_23) {
    _.each(value_19.changedMaps, function (arg1_24, arg2_10) {
      _.each(arg1_24, function (arg1_25, arg2_11) {
        var value_25 = arg1_25.indexOf(arg1_23);
        if (value_25 != -1) {
          arg1_25.splice(value_25, 1);
        }
        if (Array.isArray(arg1_25) && arg1_25.length == 0) {
          delete arg1_24[arg2_11];
        }
      });
    });
  };
  function helper_2(arg1_26) {
    if (Array.isArray(arg1_26)) {
      var value_26 = {};
      _.each(arg1_26, function (arg1_27) {
        value_26[arg1_27] = true;
      });
      arg1_26 = value_26;
    }
    return arg1_26;
  }
  value_19.add = function (arg1_28) {
    var Subscription_2 = new Subscription(arg1_28);
    Subscription_2.on("end", function () {
      Subscription_2.removeAllListeners();
      delete value_19.subscriptions[Subscription_2.subscriptionId];
    });
    var addEvent_2 = Subscription_2.addEvent;
    Subscription_2.addEvent = function (arg1_29) {
      var value_27 = {
        any: true
      };
      if (arg1_29 && arg1_29.idDevMap) {
        arg1_29.idDevMap = helper_2(arg1_29.idDevMap);
        value_27 = arg1_29.idDevMap;
      } else if (arg1_29 && arg1_29.idVarMap) {
        arg1_29.idVarMap = helper_2(arg1_29.idVarMap);
        value_27 = arg1_29.idVarMap;
      } else if (arg1_29 && arg1_29.deviceId) {
        value_27 = {};
        value_27[arg1_29.deviceId.toString()] = true;
        arg1_29.idDevMap = value_27;
        delete arg1_29.deviceId;
      } else if (arg1_29 && arg1_29.id) {
        value_27 = {};
        value_27[arg1_29.id.toString()] = true;
        arg1_29.idDevMap = value_27;
        delete arg1_29.id;
      }
      if (arg1_29.hasOwnProperty("kind")) {
        value_19.addToChangedMap(arg1_29.kind, value_27, Subscription_2);
      }
      if (arg1_29.hasOwnProperty("OnSystemEvent")) {
        value_19.addToChangedMap(arg1_29.OnSystemEvent, value_27, Subscription_2);
      }
      addEvent_2(arg1_29);
    };
    value_19.subscriptions[Subscription_2.subscriptionId] = Subscription_2;
    return Subscription_2;
  };
  value_19.endByClientId = function (arg1_30, arg2_12) {
    var value_28 = value_19.subscriptionsByClientId[arg1_30];
    if (value_28) {
      for (var value_29 = value_28.length - 1; value_29 >= 0; value_29--) {
        var value_30 = value_19.subscriptionsByClientId[arg1_30][value_29];
        logger.info("removing subscription for client ", arg1_30, " subscription id", value_30.subscriptionId, " route ", value_30.route);
        value_19.removeFromChangedMaps(value_30);
        value_30.end(function () {
          logger.info("done removing subscription.");
          if (arg2_12) arg2_12("Subscription ended: " + subscriptionId);
        });
      }
      delete value_19.subscriptionsByClientId[arg1_30];
    }
  };
  value_19.startSubscription = function (arg1_31) {
    var value_31 = value_19.subscriptions[arg1_31];
    if (value_31) value_31.start();
  };
  value_19.subscriptionMessage = function (arg1_32) {
    var value_32 = value_19.subscriptions[subscriptionId];
    if (value_32) value_32.sendMessage(arg1_32.message);
  };
  value_19.endBySubscriptionId = function (arg1_33, arg2_13) {
    var value_33 = value_19.subscriptions[arg1_33];
    if (value_33) {
      value_19.removeFromChangedMaps(value_33);
      value_33.end(function () {
        if (arg2_13) arg2_13("Subscription ended: " + arg1_33);
      });
      var value_34 = value_19.subscriptionsByClientId[value_33.clientId];
      if (value_34) {
        for (var value_35 = value_34.length - 1; value_35 >= 0; value_35--) {
          var value_36 = value_34[value_35];
          if (value_36.subscriptionId == arg1_33) {
            value_34.splice(value_35, 1);
          }
        }
        if (value_34.length == 0) {
          delete value_19.subscriptionsByClientId[value_33.clientId];
        }
      }
    }
  };
  function helper_3(arg1_34, arg2_14) {
    if (arg1_34) {
      var any_2 = arg1_34.any;
      if (Array.isArray(any_2)) {
        for (var value_37 = any_2.length - 1; value_37 >= 0; value_37--) {
          var value_38 = any_2[value_37];
          value_38.processOnSystemEvent(arg2_14);
        }
      }
      if (arg2_14.iddevice) {
        any_2 = arg1_34[arg2_14.iddevice.toString()];
        if (Array.isArray(any_2)) {
          for (var value_37 = any_2.length - 1; value_37 >= 0; value_37--) {
            var value_38 = any_2[value_37];
            value_38.processOnSystemEvent(arg2_14);
          }
        }
      }
    }
  }
  value_19.processOnSystemEvent = function (arg1_35) {
    var evtName_2 = arg1_35.evtName;
    var value_39 = value_19.changedMaps[evtName_2];
    helper_3(value_39, arg1_35);
    value_39 = value_19.changedMaps.OnAll;
    helper_3(value_39, arg1_35);
  };
  value_19.processOnDataToUiEvent = function (arg1_36, arg2_15) {
    var value_40 = value_19.changedMaps.OnDataToUI[arg2_15];
    if (Array.isArray(value_40)) {
      for (var value_41 = value_40.length - 1; value_41 >= 0; value_41--) {
        var value_42 = value_40[value_41];
        value_42.processOnDataToUiEvent(arg1_36, arg2_15);
      }
    }
    value_40 = value_19.changedMaps.OnDataToUI.any;
    if (Array.isArray(value_40)) {
      for (value_41 = value_40.length - 1; value_41 >= 0; value_41--) {
        value_42 = value_40[value_41];
        value_42.processOnDataToUiEvent(arg1_36, arg2_15);
      }
    }
  };
  value_19.processOnDataToUiRawEvent = function (arg1_37, arg2_16) {
    var value_43 = value_19.changedMaps.OnDataToUIRaw[arg2_16];
    if (Array.isArray(value_43)) {
      for (var value_44 = value_43.length - 1; value_44 >= 0; value_44--) {
        var value_45 = value_43[value_44];
        value_45.processOnDataToUiRawEvent(arg1_37, arg2_16);
      }
    }
    value_43 = value_19.changedMaps.OnDataToUIRaw.any;
    if (Array.isArray(value_43)) {
      for (value_44 = value_43.length - 1; value_44 >= 0; value_44--) {
        value_45 = value_43[value_44];
        value_45.processOnDataToUiRawEvent(arg1_37, arg2_16);
      }
    }
  };
  value_19.processRaw = function (arg1_38, arg2_17) {
    var keys_2 = Object.keys(value_19.subscriptions);
    for (var value_46 = keys_2.length - 1; value_46 >= 0; value_46--) {
      var value_47 = value_19.subscriptions[keys_2[value_46]];
      value_47.processRaw(arg1_38, arg2_17);
    }
  };
};
var reInitialize = exports.reInitialize = function () {
  if (Clients) Clients.clear();
  Clients = new ClientsObject();
  SubscriptionList = new SubscriptionListObject();
};
exports.getClients = function () {
  return Clients.clients;
};
exports.getSubscriptions = function () {
  return SubscriptionList.subscriptions;
};
var fs = require("fs");
var path = require("path");
var initializeEventStream = exports.initializeEventStream = function (arg1_39, arg2_18) {
  reInitialize();
  if (io) {
    io = null;
  }
  var value_48 = {
    logger: {
      debug: logger.debug,
      info: logger.info,
      error: logger.error,
      warn: logger.warn
    },
    pingTimeout: 60000,
    cors: {
      origin: "*",
      methods: ["GET", "POST"]
    },
    allowEIO3: true
  };
  var value_49 = config.get("transports");
  if (Array.isArray(value_49)) value_48.transports = value_49;
  io = server(arg1_39, value_48);
  logger.info(util.format("Initializing Socket.IO"));
  io.on("connection", function (arg1_40) {
    var id_3 = arg1_40.client.id;
    var address_2 = arg1_40.handshake.address;
    var JWT_2 = arg1_40.handshake.query.JWT;
    handleAccessLogs(JWT_2, arg1_40.handshake.headers);
    logger.info("Subscription client connected: ", id_3, " from ", address_2);
    Clients.add(arg1_40);
    arg1_40.emit("clientId", id_3, function (arg1_41) {
      logger.info("got ", arg1_41, "from", id_3);
    });
    arg1_40.on("disconnect", function () {
      logger.info("Got disconnect!");
      var value_50 = "";
      arg1_40.leave(id_3);
      SubscriptionList.endByClientId(id_3);
      Clients.remove(id_3);
      logger.info("Socket.io client disconnected.", id_3);
    });
    arg1_40.on("end", function () {
      var value_51 = "";
      arg1_40.leave(id_3);
      SubscriptionList.endByClientId(id_3);
      Clients.remove(id_3);
      logger.info("Socket.io client ended.", id_3);
    });
    arg1_40.on("startSubscription", function (arg1_42, arg2_19) {
      logger.info("Start subscription ", id_3);
      SubscriptionList.startSubscription(arg1_42);
      if (arg2_19) arg2_19("Start subscription: " + id_3);
    });
    arg1_40.on("endSubscription", function (arg1_43, arg2_20) {
      logger.info("End subscription:  ", arg1_43);
      SubscriptionList.endBySubscriptionId(arg1_43, arg2_20);
    });
    arg1_40.on("subscriptionMessage", function (arg1_44) {
      logger.info("End subscription ", arg1_44);
      SubscriptionList.subscriptionMessage(arg1_44);
    });
    arg1_40.on("endAllSubscriptions", function (arg1_45) {
      logger.info("End All Subscriptions ", id_3);
      SubscriptionList.endByClientId(id_3);
      if (arg1_45) arg1_45("End All Subscriptions: " + id_3);
    });
    arg1_40.on("connectterm", function (arg1_46) {
      arg1_40.on("term", function (arg1_47) {});
    });
    arg1_40.on("jwt", function (JWT_2Arg) {
      JWT_2 = JWT_2Arg;
    });
    arg1_40.on("rest", function (req_2) {
      var EventEmitter_2 = new EventEmitter();
      EventEmitter_2.url = req_2.url;
      EventEmitter_2.body = req_2.body;
      EventEmitter_2.method = req_2.method;
      EventEmitter_2.query = req_2.query || ({});
      Object.defineProperty(EventEmitter_2, "path", {
        configurable: true,
        enumerable: true,
        get: function () {
          return url.parse(this.url).pathname;
        }
      });
      var value_52 = {};
      _.each(EventEmitter_2.query, function (arg1_48, arg2_21) {
        value_52[arg2_21.toString().toUpperCase()] = decodeURIComponent(arg1_48);
      });
      EventEmitter_2.query = value_52;
      if (typeof EventEmitter_2.query.JWT != "undefined") {
        JWT_2 = EventEmitter_2.query.JWT;
      } else if (typeof JWT_2 != "undefined") {
        EventEmitter_2.query.JWT = JWT_2;
      }
      EventEmitter_2.headers = [];
      EventEmitter_2.locals = {};
      EventEmitter_2.locals.reqId = req_2.reqId;
      var value_53 = {};
      var value_54 = 200;
      var EventEmitter_3 = new EventEmitter();
      EventEmitter_3.status = function (value_54Arg) {
        value_54 = value_54Arg;
        return EventEmitter_3;
      };
      EventEmitter_3.header = function (arg1_49, arg2_22) {
        if (arguments.length === 2) {
          var value_55 = Array.isArray(arg2_22) ? arg2_22.map(String) : String(arg2_22);
          if (arg1_49.toLowerCase() === "content-type") {
            if (Array.isArray(value_55)) {
              throw new TypeError("Content-Type cannot be set to an Array");
            }
            if (!charsetRegExp.test(value_55)) {
              var value_56 = mime.charsets.lookup(value_55.split(";")[0]);
              if (value_56) value_55 += "; charset=" + value_56.toLowerCase();
            }
          }
          value_53[arg1_49] = value_55;
        } else {
          for (var value_57 in arg1_49) {
            value_53[value_57] = arg1_49[value_57];
          }
        }
        return EventEmitter_3;
      };
      EventEmitter_3.send = function (arg1_50) {
        arg1_40.emit("rest" + EventEmitter_2.locals.reqId, {
          status: value_54,
          headers: value_53,
          body: arg1_50
        });
        this.emit("finish");
      };
      EventEmitter_3.locals = {};
      arg2_18.router.handle(EventEmitter_2, EventEmitter_3, function (arg1_51) {
        logger.error("Error handling rest websocket", arg1_51);
      });
    });
  });
  io.use(function (arg1_52, arg2_23) {
    var request_3 = arg1_52.request;
    if (request_3._query && !request_3._query.JWT) {
      arg1_52.oldClient = true;
    }
    arg2_23();
  });
};
exports.anybodyListening = function (arg1_53, arg2_24) {
  if (SubscriptionList.changedMaps[arg1_53].any) return true;
  return SubscriptionList.changedMaps[arg1_53][arg2_24] || SubscriptionList.changedMaps.OnAll ? true : false;
};
exports.processOnDataToUi = function (arg1_54, arg2_25) {
  SubscriptionList.processOnDataToUiEvent(arg1_54, arg2_25);
};
exports.processOnDataToUiRaw = function (arg1_55, arg2_26) {
  SubscriptionList.processOnDataToUiRawEvent(arg1_55, arg2_26);
};
exports.processOnSystemEvent = function (arg1_56) {
  SubscriptionList.processOnSystemEvent(arg1_56);
};
exports.processRaw = function (arg1_57, arg2_27) {
  SubscriptionList.processRaw(arg1_57, arg2_27);
};
exports.addSubscription = function (arg1_58) {
  return SubscriptionList.add(arg1_58);
};
function handleAccessLogs(arg1_59, arg2_28) {
  try {
    let value_58;
    if (arg1_59) {
      value_58 = ph.parseJwt(arg1_59);
    } else if (arg2_28.authorization) {
      value_58 = ph.parseJwt(arg2_28.authorization.split(" ")[1]);
    } else {
      wsConvenience.handleAccessLogsForComposerPro(wsConvenience.developerModeToken);
      return;
    }
    logger.debug("WebSocket parsedJwt: ", value_58);
    const value_59 = {
      commonName: value_58.CommonName,
      username: value_58.UserName,
      appKey: value_58.AppKey
    };
    ph.sendAccessLogsToDataLake(value_59);
  } catch (error_5) {
    logger.error("Error while parsing JWT for connected Client. Error: " + error_5.message);
  }
}
;
