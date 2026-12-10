// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
exports.queue = function (options) {
  var value = {};
  value.queuedFunction = options.queuedFunction;
  value.queueName = options.queueName;
  value.queueStartDelay = options.queueStartDelay;
  value.queueRestartDelay = options.queueRestartDelay;
  value.queueDrain = options.queueDrain;
  value.working = false;
  value.status = "";
  value.functionQueue = [];
  value.executingFunctionQueue = [];
  value.queueStartTID = null;
  if (typeof value.queueStartDelay == "undefined") value.queueStartDelay = 1000;
  if (typeof value.queueRestartDelay == "undefined") value.queueRestartDelay = 0;
  if (!value.queueName) value.queueName = "unknown queue";
  function helper(arg1) {}
  function helper_2() {
    if (value.functionQueue.length > 0) {
      helper(value.functionQueue.length + " requests came in while running " + value.queueName);
      setImmediate(helper_3);
    } else {
      if (value.queueDrain) value.queueDrain();
      value.working = false;
    }
  }
  function helper_3() {
    helper("RunQueue");
    value.working = true;
    value.executingFunctionQueue = value.functionQueue;
    value.functionQueue = [];
    value.queuedFunction(function (arg1_2) {
      helper("Executing " + value.queueName + " callback.");
      while (value.executingFunctionQueue.length) {
        var value_2 = value.executingFunctionQueue.shift();
        try {
          var value_3 = Array.prototype.slice.call(value_2, 1);
          var value_4 = value_2[0];
          if (typeof value_4 == "function") {
            var value_5 = Array.prototype.slice.call(arguments, 0);
            for (var value_6 = 0; value_6 < value_5.length; value_6++) {
              value_3.push(value_5[value_6]);
            }
            value_4.apply(null, value_3);
          }
        } catch (error) {
          helper("Error executing " + value.queueName + " queue callback " + error.message + " " + error.stack);
        }
      }
      if (value.queueRestartDelay > 0) {
        setTimeout(helper_2, value.queueRestartDelay);
      } else {
        helper_2();
      }
    });
  }
  value.emptyQueue = function () {
    value.working = false;
    value.functionQueue = [];
    clearTimeout(value.queueStartTID);
  };
  value.enqueue = function () {
    helper("Enqueueing");
    var Array_2 = new Array(arguments.length);
    for (var value_7 = 0; value_7 < Array_2.length; ++value_7) {
      Array_2[value_7] = arguments[value_7];
    }
    value.functionQueue.push(Array_2);
    if (!value.working) {
      value.working = true;
      clearTimeout(value.queueStartTID);
      value.queueStartTID = setTimeout(function () {
        helper_3();
      }, value.queueStartDelay);
    }
  };
  return value;
};
var Promise = require("bluebird");
exports.cache = function (options_2) {
  var value_8 = {};
  value_8.cachedFunction = options_2.cachedFunction;
  value_8.cacheName = options_2.cacheName;
  value_8.cacheTimeout = options_2.cacheTimeout || 1000;
  value_8.queueDrain = options_2.queueDrain;
  value_8.idle = options_2.idle;
  value_8.cacheTimeoutTID = null;
  value_8.cachedResults = null;
  value_8.working = false;
  value_8.cacheInvalidated = false;
  value_8.status = "";
  value_8.functionQueue = [];
  value_8.futurefunctionQueue = [];
  if (typeof value_8.cacheTimeout == "undefined") value_8.cacheTimeout = 1000;
  if (!value_8.cacheName) value_8.cacheName = "unknown queue";
  function helper_4(arg1_3) {}
  value_8.invalidateCache = function () {
    helper_4("invalidate cache");
    clearTimeout(value_8.cacheTimeoutTID);
    value_8.cacheTimeoutTID = null;
    value_8.cachedResults = null;
    if (value_8.working) value_8.cacheInvalidated = true;
    checkNext();
  };
  value_8.timeoutCache = value_8.invalidateCache;
  value_8.checkNext = checkNext = function () {
    if (value_8.functionQueue.length > 0) {
      helper_4(value_8.functionQueue.length + " requests came in while running " + value_8.cacheName);
      helper_4(value_8.futurefunctionQueue.length + " future requests came in while running " + value_8.cacheName);
      setImmediate(helper_6);
    } else {
      if (value_8.cacheTimeoutTID == null) {
        if (value_8.idle) value_8.idle();
      }
      if (value_8.queueDrain) value_8.queueDrain();
    }
  };
  function helper_5() {
    helper_4("Executing " + value_8.cacheName + " callback.");
    while (value_8.cachedResults && value_8.functionQueue.length) {
      var value_9 = value_8.functionQueue.shift();
      try {
        var cachedResults_2 = value_8.cachedResults;
        var value_10 = value_9[0];
        if (typeof value_10 == "function") {
          value_10.apply(null, cachedResults_2);
        }
      } catch (error_2) {
        helper_4("Error executing " + value_8.cacheName + " queue callback " + error_2.message + " " + error_2.stack);
      }
    }
    if (value_8.cacheInvalidated) {
      value_8.functionQueue = value_8.futurefunctionQueue;
      value_8.futurefunctionQueue = [];
      value_8.invalidateCache();
      value_8.cacheInvalidated = false;
      if (value_8.functionQueue.length > 0) helper_6();
    }
    checkNext();
  }
  function helper_6() {
    helper_4("RunQueue");
    if (!value_8.working && value_8.cacheTimeoutTID == null) {
      value_8.working = true;
      var callback = function () {
        var value_12 = Array.prototype.slice.call(arguments, 0);
        value_8.cachedResults = value_12;
        helper_4(value_8.cacheTimeout);
        if (value_8.cacheTimeoutTID == null && value_8.cacheTimeout != -1) {
          value_8.cacheTimeoutTID = setTimeout(value_8.timeoutCache, value_8.cacheTimeout);
        } else value_8.cacheTimeoutTID = -1;
        helper_5();
        value_8.working = false;
      };
      var value_11 = value_8.cachedFunction(callback);
      if (value_11 && typeof value_11.then == "function") callback(value_11); else helper_5();
    } else if (value_8.cacheTimeoutTID != null) {
      helper_5();
    }
  }
  value_8.emptyQueue = function () {
    value_8.working = false;
    value_8.functionQueue = [];
    if (value_8.cacheTimeout != -1) clearTimeout(value_8.cacheTimeoutTID);
  };
  value_8.enqueue = function () {
    helper_4("Enqueueing");
    var Array_3 = new Array(arguments.length);
    for (var value_13 = 0; value_13 < Array_3.length; ++value_13) {
      Array_3[value_13] = arguments[value_13];
    }
    var Promise_2 = new Promise(function (resolve, reject) {
      if (typeof Array_3[0] != "function") {
        Array_3.unshift(resolve);
      }
      if (value_8.cacheInvalidated == true) value_8.futurefunctionQueue.push(Array_3); else value_8.functionQueue.push(Array_3);
      helper_6();
    });
    return Promise_2;
  };
  return value_8;
};
exports.cacheWithArgs = function (options_3) {
  var value_14 = {};
  value_14.cachedFunction = options_3.cachedFunction;
  value_14.cacheName = options_3.cacheName;
  value_14.cacheTimeout = options_3.cacheTimeout || 1000;
  value_14.cachedResults = {};
  value_14.timeoutCache = function () {
    var value_15 = "";
    var Array_4 = new Array(arguments.length);
    for (var value_16 = 0; value_16 < Array_4.length; ++value_16) {
      Array_4[value_16] = arguments[value_16];
      value_15 += JSON.stringify(Array_4[value_16]);
    }
    if (value_14.cachedResults[value_15]) {
      return value_14.cachedResults[value_15].timeoutCache();
    }
  };
  value_14.clear = function () {
    value_14.cachedResults = {};
  };
  value_14.enqueue = function () {
    var value_17 = "";
    var Array_5 = new Array(arguments.length);
    for (var value_18 = 0; value_18 < Array_5.length; ++value_18) {
      Array_5[value_18] = arguments[value_18];
      value_17 += JSON.stringify(Array_5[value_18]);
    }
    if (!value_14.cachedResults[value_17]) {
      value_14.cachedResults[value_17] = exports.cache({
        cachedFunction: function () {
          return value_14.cachedFunction.apply(null, Array_5);
        },
        cacheName: value_14.cacheName + ":" + value_17,
        idle: function () {
          delete value_14.cachedResults[value_17];
        },
        cacheTimeout: value_14.cacheTimeout
      });
    }
    return value_14.cachedResults[value_17].enqueue.apply(null, Array_5);
  };
  return value_14;
};
