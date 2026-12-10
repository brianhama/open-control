// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var net = require("net");
var fs = require("fs");
var tls = null;
var EventEmitter = require("events").EventEmitter;
var logger = require("./logger");
exports.socket = function (arg1, arg2) {
  var EventEmitter_2 = new EventEmitter();
  var value;
  EventEmitter_2.client = null;
  var callback = function (arg1_2) {
    logger.error("soapConnection error: " + JSON.stringify(arg1_2));
    var value_2 = "";
    EventEmitter_2.connected = false;
    EventEmitter_2.client.destroy();
    EventEmitter_2.onAuthentication = function () {};
    clearTimeout(EventEmitter_2.initTID);
    if (arg1_2.code == "ECONNREFUSED") {
      value_2 = "soapConnection Director Unavailable (" + arg1_2.code + ")";
    } else {
      value_2 = "soapConnection socket error" + JSON.stringify(arg1_2) + arg1_2.stack;
    }
    helper("error", value_2);
  };
  EventEmitter_2.initTID = null;
  EventEmitter_2.init = function (arg1_3) {
    if (EventEmitter_2.client && EventEmitter_2.client.destroy) {
      EventEmitter_2.client.destroy();
      EventEmitter_2.onAuthentication = function () {};
      EventEmitter_2.client.removeAllListeners();
    }
    if (EventEmitter_2.initTID) {
      console.log("initialized again before init complete.");
      clearTimeout(EventEmitter_2.initTID);
    }
    EventEmitter_2.initTID = setTimeout(function () {
      helper("authentication", {
        status: "failed",
        reason: "timeout"
      });
      EventEmitter_2.initTID = null;
    }, 60000);
    value = arg1_3.password;
    var value_3 = {
      host: arg1,
      port: arg2
    };
    if (arg1.endsWith("director.socket")) {
      logger.debug("SoapConnection: Using Unix Domain Socket: " + arg1);
      value_3 = arg1;
    }
    if (arg2 == "5021") {
      value_3.rejectUnauthorized = false;
      value_3.pfx = fs.readFileSync("composer.p12");
      value_3.passphrase = fs.readFileSync("composer.key", "utf8");
      tls = require("tls");
    }
    var net_2 = net;
    if (arg2 == "5021") {
      net_2 = tls;
    }
    if (EventEmitter_2.client && EventEmitter_2.client.destroy) {
      EventEmitter_2.client.destroy();
      EventEmitter_2.onAuthentication = function () {};
      clearTimeout(EventEmitter_2.initTID);
    }
    EventEmitter_2.client = net_2.connect(value_3, function () {
      helper("connect", EventEmitter_2.client);
      logger.debug("soap connection localPort/address/remotePort", EventEmitter_2.client.localPort, EventEmitter_2.client.remoteAddress, EventEmitter_2.client.remotePort);
      if (value != null && value != "") {
        var value_4 = "<c4soap name=\"AuthenticatePassword\" async=\"False\"><param name=\"password\" type=\"string\">" + value + "</param></c4soap>";
        EventEmitter_2.client.write(value_4 + "\u0000");
      } else {
        clearTimeout(EventEmitter_2.initTID);
        EventEmitter_2.initTID = null;
        logger.info("soap Connection connect handler - emitting authentication ", value);
        EventEmitter_2.initializeHandlers();
        EventEmitter_2.connected = true;
        helper("authentication", {
          status: "success",
          client: EventEmitter_2.client
        });
      }
    });
    EventEmitter_2.client.on("error", callback);
    EventEmitter_2.client.on("end", function () {
      logger.info("soapConnection: end - received fin packet from server");
    });
    EventEmitter_2.client.setEncoding("utf8");
  };
  EventEmitter_2.destroy = function () {
    logger.info("Destroying existing soap connection attempt.");
    EventEmitter_2.removeAllListeners();
    if (EventEmitter_2.client) {
      if (EventEmitter_2.client.removeAllListeners) EventEmitter_2.client.removeAllListeners();
      if (EventEmitter_2.client.end) EventEmitter_2.client.end();
      if (EventEmitter_2.client.destroy) EventEmitter_2.client.destroy();
    }
    EventEmitter_2.onAuthentication = function () {};
  };
  EventEmitter_2.initializeHandlers = function () {
    EventEmitter_2.client.removeAllListeners("data");
    EventEmitter_2.client.removeAllListeners("connect");
    EventEmitter_2.client.removeAllListeners("socketError");
    EventEmitter_2.client.on("socketError", function (arg1_4, arg2_2) {
      EventEmitter_2.client.destroy();
      logger.info("soapConnection socket socketError", arg1_4);
    });
    EventEmitter_2.client.removeAllListeners("error");
    EventEmitter_2.client.on("error", callback);
    EventEmitter_2.client.removeAllListeners("close");
    EventEmitter_2.client.on("close", function (arg1_5) {
      logger.info("soapConnection socket close.  had_error: ", arg1_5);
      EventEmitter_2.client.removeAllListeners();
      EventEmitter_2.client.destroy();
      EventEmitter_2.connected = false;
      helper("disconnect", {
        error: arg1_5
      });
    });
    EventEmitter_2.client.removeAllListeners("timeout");
    EventEmitter_2.client.on("timeout", function () {
      EventEmitter_2.client.removeAllListeners();
      EventEmitter_2.client.destroy();
      EventEmitter_2.connected = false;
      logger.info("soapConnection socket timeout");
    });
    logger.info("Socket initialized.");
  };
  function helper(arg1_6, arg2_3) {
    setImmediate(function () {
      EventEmitter_2.emit(arg1_6, arg2_3);
    });
  }
  return EventEmitter_2;
};
