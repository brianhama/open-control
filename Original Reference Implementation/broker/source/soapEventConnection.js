// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var net = require("net");
var fs = require("fs");
var tls = null;
var EventEmitter = require("events").EventEmitter;
var logger = require("./logger");
var config = require("./config");
var c4soapConnectionFactory = require("./soapConnection.js");
var watchdogcount = 0;
function stringToBoolean(input) {
  switch (input.toString().toLowerCase()) {
    case "false":
    case "no":
    case "0":
    case "":
      return false;
    default:
      return true;
  }
}
var c4soapName = new RegExp(/^<c4soap.+?name="(.+?)"/);
var splitRegexp = new RegExp(/\0/g);
exports.Events = function (arg1, arg2) {
  var EventEmitter_2 = new EventEmitter();
  var value;
  var value_2;
  var value_3;
  var value_4 = null;
  var value_5 = "<c4soap name=\"EnableEvents\" session=\"0\" operation=\"RWX\" category=\"composer\" async=\"False\"><param name=\"enable\" type=\"bool\">1</param></c4soap>";
  EventEmitter_2.client = null;
  EventEmitter_2.watchdogTID = null;
  EventEmitter_2.watchdogTimeoutValue = 90000;
  EventEmitter_2.watchdogCurrentTimeoutValue = 0;
  EventEmitter_2.queue = [];
  function helper(...value_7) {}
  EventEmitter_2.initTID = null;
  EventEmitter_2.init = function (arg1_2) {
    EventEmitter_2.destroy();
    value = arg1_2.username;
    value_2 = arg1_2.password;
    value_3 = arg1_2.callback;
    if (config.get("soapEventWatchdogTimeout")) EventEmitter_2.watchdogTimeoutValue = Number(config.get("soapEventWatchdogTimeout")) * 1000;
    EventEmitter_2.resetWatchdog(true);
    helper_2();
  };
  function helper_2() {
    EventEmitter_2.removeAllListeners();
    if (EventEmitter_2.client) {
      EventEmitter_2.client.removeAllListeners();
      EventEmitter_2.client.destroy();
      value_4 = null;
      EventEmitter_2.client = null;
    }
    value_4 = c4soapConnectionFactory.socket(arg1, arg2);
    helper("Connecting...");
    EventEmitter_2.pauseProcessing = true;
    if (EventEmitter_2.client && EventEmitter_2.client.removeAllListeners) EventEmitter_2.client.removeAllListeners("data");
    value_4.init({
      username: "",
      password: ""
    });
    value_4.on("authentication", function (arg1_3) {
      helper_3("authentication", arg1_3);
      if (arg1_3.status != "failed") {
        clearTimeout(EventEmitter_2.initTID);
        EventEmitter_2.initTID = null;
        helper(arg1_3.status);
        EventEmitter_2.client = arg1_3.client;
        EventEmitter_2.client.on("data", callback_2);
        EventEmitter_2.client.write(value_5 + "\u0000\n");
        helper_3("enabled", true);
        logger.info("Got authentication ", arg1_3.status);
      }
    });
    value_4.on("connect", function (arg1_4) {
      helper("connect");
      helper_3("connect");
    });
    value_4.on("disconnect", function () {
      helper("soap event disconnect");
      EventEmitter_2.emit("disconnect");
      EventEmitter_2.destroy();
    });
    value_4.on("error", function (arg1_5) {
      EventEmitter_2.resetWatchdog(false);
      helper("error", JSON.stringify(arg1_5));
      helper_3("error", arg1_5);
    });
  }
  EventEmitter_2.destroy = function () {
    helper("destroy");
    if (value_4 && value_4.destroy) value_4.destroy();
    EventEmitter_2.resetWatchdog(false);
    delete EventEmitter_2.client;
    EventEmitter_2.removeAllListeners();
  };
  var value_6 = "";
  var callback_2 = function (value_6Arg) {
    EventEmitter_2.resetWatchdog(true);
    value_6 += value_6Arg;
    var value_8 = false;
    var value_9 = value_6.split(splitRegexp);
    if (value_9.length > 0) value_6 = value_9.pop();
    while (value_9.length) {
      value_8 = true;
      var value_10 = value_9.shift();
      logger.perflog.log({
        level: "c4soap",
        entryType: "c4soap-event",
        start: Date.now(),
        content: value_10.substr(0, 160)
      });
      c4soapName.lastIndex = 0;
      var value_11 = "";
      if (c4soapName.exec(value_10) !== null) {
        value_11 = RegExp.$1;
      }
      EventEmitter_2.client.pause();
      if (value_3) value_3(null, value_10, value_11);
      setImmediate(function () {
        EventEmitter_2.client.resume();
      });
    }
  };
  function helper_3(arg1_6, arg2_2) {
    setImmediate(function () {
      EventEmitter_2.emit(arg1_6, arg2_2);
    });
  }
  EventEmitter_2.resetWatchdog = function (arg1_7, watchdogCurrentTimeoutValueArg) {
    clearTimeout(EventEmitter_2.watchdogTID);
    if (arg1_7) {
      if (typeof watchdogCurrentTimeoutValueArg == "undefined") {
        EventEmitter_2.watchdogCurrentTimeoutValue = EventEmitter_2.watchdogTimeoutValue;
      } else {
        EventEmitter_2.watchdogCurrentTimeoutValue = watchdogCurrentTimeoutValueArg;
      }
      EventEmitter_2.watchdogTID = setTimeout(EventEmitter_2.watchdog, EventEmitter_2.watchdogCurrentTimeoutValue);
    }
  };
  EventEmitter_2.watchdog = function () {
    logger.warn("watchdog fired because no events seen for last " + EventEmitter_2.watchdogCurrentTimeoutValue + "ms.  emitting timeout");
    EventEmitter_2.emit("disconnect");
    EventEmitter_2.destroy();
    logger.warn("should get a disconnect event here.");
  };
  return EventEmitter_2;
};
