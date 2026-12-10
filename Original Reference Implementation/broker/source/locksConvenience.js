// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var _ = require("lodash");
var rh = require("./routeHelper.js");
var Promise = require("bluebird");
var dsdc;
var director = null;
var itemsRoutes = null;
var ev = null;
var logger = null;
var config = null;
var initialized = false;
var bindingManager = null;
exports.categoryRoutes = require("express").Router();
exports.categoryDeviceRoutes = require("express").Router();
exports.init = function () {
  if (initialized) return;
  director = require("./director");
  bindingManager = require("./bindingManager.js");
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  setupRoutes();
  if (!dsdc) dsdc = Promise.promisify(director.sendDeviceCommand);
  initialized = true;
};
var lockIds = [];
var navCache = require("./navigatorCache.js");
var lockBindingCache = navCache.navigatorCache({
  cacheFunction: function () {
    return new Promise(function (resolve, reject) {
      bindingManager.Connections_GetBindingsByClass("RELAY", "Input", function (arg1, arg2) {
        try {
          if (arg1) {
            reject(arg1);
            return;
          }
          lockIds = [];
          var items = [];
          for (var value = 0; value < arg2.length; value++) {
            var value_2 = arg2[value];
            var value_3 = director.ItemTableIndexedByDevice[value_2.id];
            if (value_3.proxy == "relaysingle_doorlock_c4") {
              items.push(value_2);
              lockIds.push(value_2.id);
            }
          }
          resolve(items);
        } catch (error) {
          reject(error);
        }
      });
    });
  },
  cacheName: "lock_bindings",
  objectLabel: "lock_bindings"
});
function setupRoutes() {
  director.once("bProjectParsedByBroker", function (arg1_2) {
    lockBindingCache.flushCache();
  });
  director.on("OnItemRemoved", function (arg1_3) {
    if (lockIds.indexOf(arg1_3.iditem) != -1) {
      lockBindingCache.flushCache();
    }
  });
  director.on("OnItemNameChanged", function (arg1_4) {
    director.once("bProjectParsedByBroker", function () {
      if (lockIds.indexOf(arg1_4.iditem) != -1) {
        lockBindingCache.flushCache();
      }
    });
  });
  director.on("OnItemAdded", function (arg1_5) {
    director.once("bProjectParsedByBroker", function () {
      var value_4 = director.ItemTableIndexedByDevice[arg1_5.iditem];
      if (value_4 && value_4.proxy == "relaysingle_doorlock_c4") {
        lockBindingCache.flushCache();
      }
    });
  });
  director.on("OnBindingAdded", function (arg1_6) {
    if (arg1_6.iddeviceconsumer) {
      var value_5 = director.ItemTableIndexedByDevice[arg1_6.iddeviceconsumer];
      if (value_5 && value_5.proxy == "relaysingle_doorlock_c4") {
        if (arg1_6.classname == "RELAY") {
          lockBindingCache.flushCache();
        }
      }
    }
  });
  director.on("OnBindingRemoved", function (arg1_7) {
    if (arg1_7.iddeviceconsumer) {
      var value_6 = director.ItemTableIndexedByDevice[arg1_7.iddeviceconsumer];
      if (value_6 && value_6.proxy == "relaysingle_doorlock_c4") {
        if (arg1_7.classname == "RELAY") {
          lockBindingCache.flushCache();
        }
      }
    }
  });
  lockBindingCache.setupRoutes(exports.categoryRoutes, "/navigator/lock_bindings");
}
