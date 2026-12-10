// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var config = require("./config");
var winston = require("winston");
var fs = require("fs");
var _ = require("lodash");
var Path = require("path");
var logger;
function initializeLogger() {
  var value = config.get("log_level");
  if (!value) value = "verbose";
  var value_2 = winston.format.combine(winston.format.timestamp({
    format: function () {
      return "" + new Date().toString().substr(4, 20);
    }
  }), winston.format.splat(), winston.format.printf(function (arg1) {
    var callback = function (arg1_2) {
      var items = [];
      for (var value_5 = 0; value_5 < arg1_2.length; value_5++) {
        if (_.isObject(arg1_2[value_5])) {
          items.push(JSON.stringify(arg1_2[value_5]));
        } else {
          items.push(arg1_2[value_5]);
        }
      }
      return items;
    };
    var value_4 = "";
    if (arg1.meta) {
      if (_.isArray(arg1.meta)) {
        value_4 = " " + callback(arg1.meta).join(" ");
      } else if (_.isObject(arg1.meta)) {
        value_4 = " " + JSON.stringify(arg1.meta);
      } else {
        value_4 = " " + arg1.meta;
      }
    }
    var message_2 = arg1.message;
    if (_.isObject(arg1.message)) {
      message_2 = JSON.stringify(arg1.message);
    }
    return arg1.timestamp + " - " + arg1.level + ": " + message_2 + value_4;
  }));
  logger = module.exports = winston.createLogger({
    level: value,
    format: value_2,
    exitOnError: false
  });
  var value_3 = config.get("log_file");
  if (value_3 && config.get("appdataBrokerPath")) value_3 = Path.join(config.get("appdataBrokerPath"), "logs", value_3);
  if (value_3) {
    try {
      fs.unlinkSync(value_3);
    } catch (error) {}
    logger.add(new winston.transports.File({
      filename: value_3
    }));
  } else {
    logger.add(new winston.transports.Console());
  }
  _.mixin({
    guid: function () {
      return ("xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx").replace(/[xy]/g, function (arg1_3) {
        var value_6 = Math.random() * 16 | 0, value_7 = arg1_3 == "x" ? value_6 : value_6 & 3 | 8;
        return value_7.toString(16);
      });
    }
  });
  logger.AppId = _.guid();
  logger.perflog = winston.createLogger({
    levels: {
      none: 0,
      broker: 1,
      c4soap: 2,
      all: 3
    },
    level: "none",
    silent: true
  });
  logger.setPerflogType = function (levelArg) {
    logger.perflog.level = levelArg;
    if (levelArg == "none") {
      logger.perflog.silent = true;
      logger.perflog.clear();
    } else {
      logger.perflog.silent = false;
      logger.perflog.add(new winston.transports.File({
        filename: Path.join(config.get("brokerTempPath"), "brokerperf.log")
      }));
    }
  };
  logger.clearPerflog = function () {
    try {
      fs.unlinkSync(Path.join(config.get("brokerTempPath"), "brokerperf.log"));
    } catch (error_2) {}
  };
}
initializeLogger();
