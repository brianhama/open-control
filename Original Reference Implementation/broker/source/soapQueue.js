// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var net = require("net");
var fs = require("fs");
var tls = null;
var c4soapConnectionFactory = require("./soapConnection.js");
var logger = require("./logger");
var config = require("./config");
var winston = require("winston");
var qlog = winston.createLogger({
  silent: true,
  transports: []
});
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
exports.Queue = function (arg1, arg2) {
  var value = {};
  var value_2;
  var value_3;
  value.pauseProcessing = true;
  value.curCmd = null;
  value.queueTimeoutTID = null;
  value.reconnectTimerID = null;
  value.retryNum = 0;
  var value_4 = config.get("soapQueueTimeout");
  if (typeof value_4 == "undefined") {
    value_4 = 180000;
  } else {
    value_4 = Number(value_4) * 1000;
  }
  var value_5 = null;
  var value_6 = null;
  value.client = null;
  value.queue = [];
  function helper(...value_8) {}
  function helper_2() {
    helper("Restart soap queue");
    clearTimeout(value.queueTimeoutTID);
    if (value.client && value.client.removeAllListeners) value.client.removeAllListeners("data");
    if (value.curCmd) value.queue.push(value.curCmd);
    value.curCmd = null;
    value.pauseProcessing = false;
    value.processQueue();
    value.retryNum = 0;
  }
  function helper_3() {
    helper("Timeout.  Retrying: ", value.curCmd);
    if (value.client) value.client.removeAllListeners("data");
    value.pauseProcessing = true;
    clearTimeout(value.queueTimeoutTID);
    value.queueTimeoutTID = null;
    helper_5(10000, "Timeout Queue");
    value.curCmd = null;
  }
  value.init = function (arg1_2) {
    value_2 = arg1_2.username;
    value_3 = arg1_2.password;
    value_5 = arg1_2.callback;
    if (arg1_2.timeout) value_4 = arg1_2.timeout;
    helper_5(0, "Init");
  };
  function helper_4(arg1_3) {
    if (value.curCmd && value.curCmd.callback) {
      helper(arg1_3);
      value.curCmd.callback(new Error("Emptying queue. " + arg1_3));
      value.curCmd = null;
    }
    while (value.queue.length > 0) {
      var value_9 = value.queue.pop();
      if (value_9.callback) {
        value_9.callback(new Error("Emptying queue. " + arg1_3));
      }
    }
  }
  function helper_5(arg1_4, arg2_2) {
    value.retryNum = value.retryNum + 1;
    if (value.retryNum > 9) {
      logger.error("Waited 90 seconds without connecting to director.  Will exit and try again.");
      process.exit();
    }
    clearTimeout(value.reconnectTimerID);
    clearTimeout(value.queueTimeoutTID);
    if (value_6) {
      value_6.destroy();
      value_6 = null;
    }
    try {
      helper_4(arg2_2);
    } catch (error_2) {
      logger.info("Exception trying to clear the soap queue: ", error_2.message);
    }
    logger.info("Initializing soap command queue connection in " + arg1_4 + "ms." + " Reason: " + arg2_2);
    value.reconnectTimerID = setTimeout(helper_6, arg1_4);
  }
  function helper_6() {
    clearTimeout(value.reconnectTimerID);
    value.reconnectTimerID = null;
    items = [];
    if (value_6) {
      value_6.destroy();
      value_6 = null;
    }
    value_6 = c4soapConnectionFactory.socket(arg1, arg2);
    value.pauseProcessing = true;
    if (value.client && value.client.removeAllListeners) value.client.removeAllListeners();
    value_6.init({
      username: value_2,
      password: value_3
    });
    value_6.on("authentication", function (arg1_5) {
      if (arg1_5.status == "success") {
        helper(arg1_5.status);
        value.client = arg1_5.client;
        helper_2();
      }
      if (value_5) value_5(arg1_5);
    });
    value_6.on("connect", function (arg1_6) {
      helper("connect");
    });
    value_6.on("disconnect", function () {
      helper_5(10000, "soap queue disconnected");
    });
    value_6.on("error", function (arg1_7) {
      helper_5(10000, "soap queue error " + JSON.stringify(arg1_7));
    });
  }
  value.request = function (arg1_8) {
    value.queue.unshift(arg1_8);
    if (!value.pauseProcessing) {
      setImmediate(value.processQueue);
    } else if (!value.queueTimeoutTID) {
      value.queueTimeoutTID = setTimeout(helper_3, value_4);
    }
  };
  value.processQueue = function () {
    if (value.curCmd) return;
    value.curCmd = value.queue.pop();
    if (value.curCmd) {
      value.queueTimeoutTID = setTimeout(helper_3, value_4);
      callback_2(value.curCmd, function () {
        value.curCmd = null;
        value.queueTimeoutTID = clearTimeout(value.queueTimeoutTID);
        setImmediate(value.processQueue);
      });
    }
  };
  var items = [];
  var value_7 = /async\s*=\s*\"(\w+)\"/i;
  var callback_2 = function (arg1_9, arg2_3) {
    helper("Executing command ", arg1_9.command);
    var command_2 = arg1_9.command;
    var callback_3 = arg1_9.callback;
    var onConnect_2 = arg1_9.onConnect;
    var value_10 = true;
    var value_11 = command_2.match(value_7);
    if (value_11) {
      var value_12 = command_2.match(value_7)[1];
      if (typeof value_12 == "string") value_10 = stringToBoolean(value_12);
    }
    if (value_10) {
      try {
        if (value.client.writable) {
          qlog.info("Writing async ", command_2);
          logger.perflog.log({
            level: "c4soap",
            entryType: "c4soap-request-async",
            start: Date.now(),
            content: command_2
          });
          value.client.write(command_2 + "\u0000\n");
          if (callback_3) callback_3(null);
          helper("finished executing async true command ", arg1_9.command);
          arg2_3();
          return;
        } else {
          arg2_3();
          helper_5(10000, "Socket Not Writable");
          return;
        }
      } catch (error_3) {
        logger.error("Socket error:", error_3.message, error_3.stack);
        arg2_3();
        if (error_3.message != "Can't set headers after they are sent.") {
          helper_5(10000, error_3.message);
        }
        return;
      }
    }
    var value_13 = 0;
    var callback_4 = function (arg1_10) {
      qlog.info(arg1_10);
      var value_14 = arg1_10.split(/\0/g);
      if (value_14.length > 0) {
        items.push(value_14[0]);
      }
      var items_2 = [];
      if (value_14.length > 1) {
        items_2 = [items.join("")];
        for (var value_15 = 1; value_15 < value_14.length - 1; value_15++) {
          items_2.push(value_14[value_15]);
        }
        items = [value_14[value_14.length - 1]];
      } else return;
      while (items_2.length) {
        var value_16 = items_2.shift();
        helper("msg:", value_16.substr(0, 120));
        logger.perflog.log({
          level: "c4soap",
          entryType: "c4soap-response",
          start: value_13,
          end: Date.now(),
          elapsed: Date.now() - value_13,
          content: value_16.substr(0, 160)
        });
        if (callback_3) {
          if (value_16.indexOf("Project is locked</c4soap>") != -1) {
            callback_3(new Error("Project is locked"));
          } else {
            value.client.pause();
            callback_3(null, value_16);
            setImmediate(function () {
              value.client.resume();
            });
          }
        }
        value.client.removeListener("data", callback_4);
        arg2_3();
      }
    };
    if (value.client) {
      try {
        if (value.client.writable) {
          value.client.on("data", callback_4);
          qlog.info("writing sync ", command_2);
          value_13 = Date.now();
          value.client.write(command_2 + "\u0000\n");
        } else {
          logger.error("Socket not writable");
          arg2_3();
          helper_5(10000, "Socket not Writable");
          return;
        }
      } catch (error_4) {
        console.log("Socket error:", error_4.message);
        arg2_3();
        if (error_4.message != "Can't set headers after they are sent.") {
          helper_5(10000, error_4.message);
        }
        return;
      }
    }
  };
  return value;
};
