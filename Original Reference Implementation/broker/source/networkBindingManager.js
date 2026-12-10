// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var sift = require("sift");
var Promise = require("bluebird");
var loki = require("lokijs");
var async = require("async");
var events = require("events");
const {performance, PerformanceObserver} = require("perf_hooks");
var stats = require("./stats");
var queueAndThrottle = require("./queueAndThrottle.js");
exports = module.exports = new events.EventEmitter();
var db = new loki("networkbindingManager");
var director = null;
var logger = null;
var config = null;
var itemsRoutes = null;
exports.init = function () {
  director = require("./director");
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  director.on("OnZigbeeNodeOnline", function (arg1) {
    exports.updateNetworkOnlineStatus(arg1);
  });
  director.on("OnZigbeeNodeOffline", function (arg1_2) {
    exports.updateNetworkOnlineStatus(arg1_2);
  });
  director.on("OnDeviceOnline", function (arg1_3) {
    exports.updateNetworkOnlineStatus(arg1_3);
  });
  director.on("OnDeviceOffline", function (arg1_4) {
    exports.updateNetworkOnlineStatus(arg1_4);
  });
  director.on("OnDeviceIdentified", function (arg1_5) {
    cacheItemNetworkBindingsThrottled(arg1_5.iddevice);
  });
  director.on("bOnItemAdded", function (arg1_6) {
    getNetworkConnectionsByDevice(arg1_6.iditem);
    getNetworkBindingsByDevice(arg1_6.iditem);
  });
  setupRoutes();
  return router;
};
var emitEvent;
exports.emitEvent = emitEvent = function (arg1_7, arg2) {
  setImmediate(function () {
    exports.emit(arg1_7, arg2);
  });
};
var emitEventThrottled = _.throttle(emitEvent, 2000, {
  leading: false,
  trailing: true
});
exports.reset = function () {
  netconnections.clear();
  netbindings.clear();
  emitEvent("bNetworkConnectionsChanged");
  emitEvent("bNetworkBindingsChanged");
};
var netbindings;
exports.netbindings = netbindings = db.addCollection("networkBindings", {
  indices: ["deviceid", "networkbindingid", "addresstype", "addr", "uuid", "status"]
});
var netconnections;
exports.netconnections = netconnections = db.addCollection("networkConnections", {
  indices: ["deviceid", "bindingid", "port", "state", "address"]
});
exports.getNetworkInfo = function () {
  performance.mark("getnetworkinfo-begin");
  logger.verbose("getting new NetworkConnections and NetworkBindings.");
  return exports.getNetworkConnections().then(function () {
    return exports.getNetworkBindings();
  }).then(function () {
    performance.mark("getnetworkinfo-end");
    performance.measure("getnetworkinfo", "getnetworkinfo-begin", "getnetworkinfo-end");
  }).catch(function (error_2) {
    logger.error("Error in getNetworkInfo:", error_2);
    return Promise.reject(error_2);
  });
};
var LastNetworkConnectionsUpdate = 0;
exports.NetworkConnectionsUpdateInterval = 60;
exports.updateNetworkOnlineStatus = function (arg1_8) {
  stats.increment("updateNetworkOnlineStatus");
  function helper() {
    let value = netconnections.find({
      deviceid: arg1_8.iditem,
      port: arg1_8.port
    })[0];
    if (value) {
      var state_2 = value.state;
      if (arg1_8.evtName == "OnDeviceOffline") {
        value.state = 0;
      } else if (arg1_8.evtName == "OnDeviceOnline") {
        value.state = 1;
      }
      if (value.state != state_2) {
        netconnections.update(value);
        emitEvent("bNetworkConnectionsChanged");
      } else {
        logger.info("Redundant event " + JSON.stringify(arg1_8) + " received, not forwarded");
      }
    } else {
      logger.warn("Received " + arg1_8.evtName + " from director for ID " + arg1_8.iditem + ":" + arg1_8.port + " with no matching entry in the connection table");
    }
  }
  return Promise.resolve().then(function () {
    if (arg1_8.evtName.indexOf("OnDevice") == 0) {
      helper();
    } else if (arg1_8.evtName.indexOf("OnZigbeeNode") == 0) {
      let value_2 = netconnections.find({
        address: arg1_8.euid
      });
      if (value_2) {
        var state_3 = value_2.state;
        if (arg1_8.evtName == "OnZigbeeNodeOffline") {
          value_2.state = 0;
        } else if (arg1_8.evtName == "OnZigbeeNodeOnline") {
          value_2.state = 1;
        }
        if (value_2.state != state_3) {
          netconnections.update(value_2);
          emitEvent("bNetworkConnectionsChanged");
        } else {
          logger.info("Redundant event " + JSON.stringify(arg1_8) + " received, not forwarded");
        }
      } else {
        logger.warn("Received " + arg1_8.evtName + " from director for address " + arg1_8.euid + " but no entry matches");
      }
    } else {
      throw new Error("updateNetworkOnlineStatus called with invalid event type " + arg1_8.evtName);
    }
  });
};
function waitForItem(arg1_9) {
  return new Promise(function (resolve_2, reject_2) {
    var value_3 = rh.onWithTimeout(director, "bOnItemAdded", function (arg1_10) {
      if (arg1_10.iditem == arg1_9) {
        value_3({
          clear: true,
          removeListener: true
        });
        resolve_2();
      }
    }, function (arg1_11) {
      value_3({
        clear: true,
        removeListener: true
      });
      reject_2();
    }, 20000);
  });
}
exports.parseNetworkConnections = function (arg1_12) {
  var value_4 = {};
  var items = [];
  for (let value_6 of arg1_12) {
    if (value_6.deviceid && director.ItemTableIndexedByDevice) {
      var value_5 = director.ItemTableIndexedByDevice[value_6.deviceid];
      if (value_5) {
        var isOnline_2 = value_5.isOnline;
        if (typeof value_4[value_6.deviceid] == "undefined") {
          value_4[value_6.deviceid] = [];
          value_5.isOnline = false;
        }
        if (value_6.address == "127.0.0.1") {
          value_6.address = config.get("currentDirectorIP");
          value_6.isLocalhost = true;
        }
        value_4[value_6.deviceid].push(value_6);
        items.push(value_6);
        value_5.isOnline = value_5.isOnline || value_6.state == 1;
        if (value_5.isOnline != isOnline_2) {
          director.Items.update(value_5);
          logger.info("Item " + value_5.name + " online/offline status changed - throttling notify item tree change.");
          emitEventThrottled("bItemOnlineStatusChanged", {
            id: value_5.id,
            status: value_5.isOnline
          });
        }
      } else {
        logger.info("Can't find item " + value_6.deviceid + " in director's item table.");
      }
    }
  }
  return items;
};
var getNetworkConnections;
exports.getNetworkConnections = getNetworkConnections = function () {
  LastNetworkConnectionsUpdate = Date.now();
  return director.sendCommandPromise("GetNetworkConnections", {}, false).then(function (arg1_13) {
    var items_2 = [];
    var c4soap_2 = rh.parser.toJson(arg1_13, {
      sanitize: false,
      object: true,
      coerce: true
    }).c4soap;
    if (c4soap_2.connections && c4soap_2.connections.connection) items_2 = c4soap_2.connections.connection;
    if (!Array.isArray(items_2)) items_2 = [items_2];
    let value_7 = exports.parseNetworkConnections(items_2);
    let value_8 = {};
    for (let value_9 of netconnections.data) {
      value_8[value_9.name + ":" + value_9.deviceid + ":" + value_9.bindingid + ":" + value_9.port] = value_9;
    }
    let value_10 = {};
    for (let value_11 of value_7) {
      let value_13 = value_11.name + ":" + value_11.deviceid + ":" + value_11.bindingid + ":" + value_11.port;
      let value_14 = value_8[value_13];
      if (value_14) {
        if (rh.mergeChanged(value_14, value_11)) {
          netconnections.update(value_14);
        }
      } else {
        if (!value_10[value_13]) netconnections.insert(value_11);
      }
      value_10[value_13] = value_11;
      delete value_8[value_13];
    }
    for (let value_12 of Object.keys(value_8)) {
      netconnections.remove(value_8[value_12]);
    }
    emitEvent("bNetworkConnectionsChanged");
  }).catch(function (error_3) {
    logger.error("Error in GetNetworkConnections", error_3);
    return Promise.reject(error_3);
  });
};
var getNetworkConnectionsThrottled = _.throttle(getNetworkConnections, 2000, {
  leading: false,
  trailing: true
});
var getNetworkConnectionsByDevice;
exports.getNetworkConnectionsByDevice = getNetworkConnectionsByDevice = function (arg1_14) {
  return director.sendCommandPromise("GetNetworkConnectionsByDevice", {
    iddevice: arg1_14
  }, false).then(function (arg1_15) {
    var items_3 = [];
    var c4soap_3 = rh.parser.toJson(arg1_15, {
      sanitize: false,
      object: true,
      coerce: true
    }).c4soap;
    if (c4soap_3.connections && c4soap_3.connections.connection) items_3 = c4soap_3.connections.connection;
    if (!Array.isArray(items_3)) items_3 = [items_3];
    let value_15 = exports.parseNetworkConnections(items_3);
    let value_16 = {};
    for (let value_17 of netconnections.data) {
      value_16[value_17.name + ":" + value_17.deviceid + ":" + value_17.bindingid + ":" + value_17.port] = value_17;
    }
    let value_18 = {};
    for (let value_19 of value_15) {
      let value_20 = value_19.name + ":" + value_19.deviceid + ":" + value_19.bindingid + ":" + value_19.port;
      let value_21 = value_16[value_20];
      if (value_21) {
        if (rh.mergeChanged(value_21, value_19)) {
          netconnections.update(value_21);
        }
      } else {
        if (!value_18[value_20]) netconnections.insert(value_19);
      }
      value_18[value_20] = value_19;
      delete value_16[value_20];
    }
    emitEvent("bNetworkConnectionsChanged");
  }).catch(function (error_4) {
    logger.error("Error in GetNetworkConnectionsByDevice", error_4);
    return Promise.reject(error_4);
  });
};
var getNetworkConnectionsByDeviceThrottled = _.throttle(getNetworkConnectionsByDevice, 2000, {
  leading: false,
  trailing: true
});
var getNetworkBindings;
exports.getNetworkBindings = getNetworkBindings = function () {
  return director.sendCommandPromise("GetNetworkBindings", {}, false).then(function (arg1_16) {
    var networkbinding_2 = rh.parser.toJson(arg1_16, {
      sanitize: false,
      object: true,
      coerce: true
    }).c4soap.networkbindings.networkbinding;
    if (networkbinding_2 === undefined) networkbinding_2 = [];
    if (networkbinding_2 && !Array.isArray(networkbinding_2)) networkbinding_2 = [networkbinding_2];
    if (networkbinding_2) {
      for (var value_22 = 0; value_22 < networkbinding_2.length; value_22++) {
        director.addBindingTypeToItem(networkbinding_2[value_22]);
      }
    }
    var value_23 = {};
    _.each(networkbinding_2, function (arg1_17) {
      if (!value_23[arg1_17.deviceid]) {
        value_23[arg1_17.deviceid] = {};
      }
      if (arg1_17.addr == "127.0.0.1") {
        arg1_17.addr = config.get("currentDirectorIP");
        arg1_17.isLocalhost = true;
      }
      value_23[arg1_17.deviceid][arg1_17.networkbindingid] = arg1_17;
    });
    netbindings.clear();
    netbindings.insert(JSON.parse(JSON.stringify(networkbinding_2)));
    emitEvent("bNetworkBindingsChanged", networkbinding_2);
  }).catch(function (error_5) {
    logger.error("Error in GetNetworkBindings", error_5);
    return Promise.reject(error_5);
  });
};
exports.idForUUIDInProject = function (arg1_18) {
  var value_24;
  let value_25 = exports.netbindings.find({
    uuid: arg1_18
  })[0];
  if (value_25) value_24 = value_25.deviceid;
  return value_24;
};
var netInfoQueue = queueAndThrottle.queue({
  queuedFunction: exports.getNetworkInfo,
  queueName: "getNetworkInfoQueue"
});
var getNetworkBindingsByDevice;
exports.getNetworkBindingsByDevice = getNetworkBindingsByDevice = function (arg1_19) {
  return director.sendCommandPromise("GetNetworkBindingsByDevice", {
    iddevice: arg1_19
  }, false).then(function (arg1_20) {
    var value_26 = rh.parser.toJson(arg1_20, {
      object: true
    });
    var networkbinding_3 = value_26.c4soap.networkbindings.networkbinding;
    if (networkbinding_3 && !Array.isArray(networkbinding_3)) networkbinding_3 = [networkbinding_3];
    if (networkbinding_3 && networkbinding_3[0]) director.addBindingTypeToItem(networkbinding_3[0]);
    _.each(networkbinding_3, function (arg1_21) {
      if (arg1_21.addr == "127.0.0.1") {
        arg1_21.addr = config.get("currentDirectorIP");
        arg1_21.isLocalhost = true;
      }
    });
    _.each(networkbinding_3, function (arg1_22) {
      let value_27 = netbindings.find({
        deviceid: arg1_22.deviceid,
        networkbindingid: arg1_22.networkbindingid
      })[0];
      if (value_27) {
        if (rh.mergeChanged(value_27, arg1_22)) netbindings.update(value_27);
      } else {
        netbindings.insert(arg1_22);
      }
    });
    return networkbinding_3;
  });
};
var Identify;
exports.Identify = Identify = function (arg1_23, arg2_2, arg3) {
  director.sendCommand("GetItem", {
    iditem: arg1_23,
    filter: 0
  }, false, function (arg1_24, arg2_3) {
    var c4soap_4 = rh.parser.toJson(arg2_3, {
      sanitize: false,
      object: true,
      excludeTags: rh.ItemExcludeTags
    }).c4soap;
    if (!c4soap_4.item) {
      arg3({
        message: "Item not found."
      }, null);
      return;
    }
    var search_types_2 = c4soap_4.item.devicedata.search_types;
    var search_type_2 = c4soap_4.item.devicedata.search_type;
    var value_28 = "";
    var value_29 = "";
    if (search_types_2) {
      if (Array.isArray(search_types_2.type)) search_types_2 = search_types_2.type; else search_types_2 = [search_types_2.type];
    }
    if (search_type_2) {
      value_28 = search_type_2;
    } else {
      if (search_types_2 && search_types_2.length > 0) {
        value_28 = search_types_2[0];
        for (var value_30 = 1; value_30 < search_types_2.length; value_30++) {
          value_29 += "<type>" + search_types_2[value_30] + "</type>";
        }
      }
    }
    if (value_28 == "") {
      arg3("networkBindingManager.identify: No search types in driver item: " + arg2_3, null);
      return;
    }
    var value_31 = "<c4soap name=\"IdentifyDevice\" async=\"False\"><param name=\"iddevice\" type=\"number\">" + arg1_23 + "</param><param name=\"type\" type=\"string\">" + value_28 + "</param><param name=\"types\" type=\"string\"><search_types>" + value_29 + "</search_types></param><param name=\"idbinding\" type=\"number\">" + arg2_2 + "</param></c4soap>";
    director.c4soap(value_31, function (arg1_25, arg2_4) {
      if (arg1_25) {
        arg3({
          message: arg1_25.message
        }, null);
        return;
      }
      logger.info("Identify Request Sent.");
      if (arg3) arg3(null, {
        result: "Identify Request Sent"
      });
    });
  });
};
var addAddressToDefaultBinding;
exports.addAddressToDefaultBinding = addAddressToDefaultBinding = function (arg1_26, arg2_5, arg3_2, arg4, arg5) {
  getNetworkBindingsByDevice(arg1_26).then(function (arg1_27) {
    var value_32 = 0;
    var value_33 = false;
    _.each(arg1_27, function (arg1_28) {
      if (value_33) return;
      if (arg3_2 > 0) {
        const items_4 = [rh.AddressType.AT_UUID, rh.AddressType.AT_SSL, rh.AddressType.AT_IP, rh.AddressType.AT_SSL_HOSTNAME, rh.AddressType.AT_HOSTNAME];
        if (items_4.includes(arg1_28.addresstype)) {
          if (items_4.includes(arg3_2)) {
            value_33 = true;
            value_32 = arg1_28.networkbindingid;
          }
        } else if (arg1_28.addresstype == rh.AddressType.AT_ZIGBEE) {
          if ([rh.AddressType.AT_ZIGBEE].indexOf(arg3_2) != -1) {
            value_33 = true;
            value_32 = arg1_28.networkbindingid;
          }
        } else if (arg1_28.addresstype == rh.AddressType.AT_ZWAVE) {
          if ([rh.AddressType.AT_ZWAVE].indexOf(arg3_2) != -1) {
            value_33 = true;
            value_32 = arg1_28.networkbindingid;
          }
        }
      } else if (arg3_2 == 0 || typeof arg3_2 == "undefined") {
        value_33 = true;
        value_32 = arg1_28.networkbindingid;
      }
    });
    addNetworkBinding(arg1_26, value_32, arg3_2, arg2_5, arg4, function (arg1_29, arg2_6) {
      if (arg5) arg5(arg1_29, value_32);
    });
  });
};
var addNetworkBinding;
exports.addNetworkBinding = addNetworkBinding = function (arg1_30, arg2_7, arg3_3, arg4_2, arg5_2, arg6) {
  director.sendCommand("AddNetworkBinding", {
    idDevice: arg1_30,
    networkbindingid: arg2_7,
    type: arg3_3,
    address: arg4_2,
    searchtype: arg5_2
  }, false, function (arg1_31, arg2_8) {
    if (arg6) arg6(arg1_31, arg2_8);
  });
};
exports.cancelIdentify = function () {
  director.sendCommand("CancelIdentify", {}, false, function (arg1_32, arg2_9) {
    _.each(director.DeviceZServersTable, function (arg1_33) {
      director.sendCommand("AllowZigbeeJoin", {
        iddevice: arg1_33,
        timeout: 0,
        open_mode: "False"
      }, false, function () {});
    });
  });
};
exports.manualIdentify = function (arg1_34, arg2_10, arg3_4, arg4_3, arg5_3) {
  addAddressToDefaultBinding(arg1_34, arg2_10, arg3_4, arg4_3, function (arg1_35, arg2_11) {
    if (arg1_35) {
      logger.warn(arg1_35);
      arg5_3(arg1_35, null);
      return;
    }
    arg5_3(null, arg1_34);
  });
};
exports.initializeNetworkBindings = function () {
  return exports.getNetworkInfo();
};
Object.defineProperty(exports, "connections", {
  get: function () {
    return exports.netconnections.chain().data({
      removeMeta: true
    });
  }
});
Object.defineProperty(exports, "bindings", {
  get: function () {
    return exports.netbindings.chain().data({
      removeMeta: true
    });
  }
});
var connectionUpdateTID;
var processNetworkBinding;
exports.processNetworkBinding = processNetworkBinding = function (arg1_36) {
  logger.info("Processing network binding event: " + JSON.stringify(arg1_36));
  if (arg1_36.evtName == "OnNetworkBindingAdded") {
    let value_35 = netbindings.find({
      deviceid: arg1_36.iddevice,
      networkbindingid: arg1_36.idbinding
    })[0];
    if (value_35) {
      if (arg1_36.addresstype == 1) {
        value_35.uuid = arg1_36.address;
        value_35.addr = "";
        value_35.addresstype = arg1_36.addresstype;
      } else if (arg1_36.addresstype == 2) {
        value_35.addr = arg1_36.address;
        value_35.uuid = "";
        value_35.addresstype = arg1_36.addresstype;
      } else {
        value_35.addr = arg1_36.address;
        value_35.addresstype = arg1_36.addresstype;
        netbindings.update(value_35);
      }
      emitEvent("bNetworkBindingsChanged");
    } else {
      logger.info("OnNetworkBindingAdded before it is in netbindings database");
    }
    cacheItemNetworkConnectionsThrottled(arg1_36.iddevice);
    cacheItemNetworkBindingsThrottled(arg1_36.iddevice);
    return;
  }
  if (arg1_36.evtName == "OnNetworkBindingRemoved") {
    let value_36 = netconnections.find({
      deviceid: arg1_36.iddevice,
      bindingid: arg1_36.idbinding
    });
    for (let value_37 of value_36) {
      let value_39 = false;
      if (value_37.state != 0) {
        value_39 = true;
        value_37.state = 0;
      }
      if (value_37.address != "") {
        value_39 = true;
        value_37.address = "";
      }
      if (value_39) {
        netconnections.update(value_37);
        emitEvent("bNetworkConnectionsChanged");
      }
    }
    let value_38 = netbindings.find({
      deviceid: arg1_36.iddevice,
      networkbindingid: arg1_36.idbinding
    })[0];
    if (value_38 && (value_38.uuid != "" || value_38.addr != "" || value_38.ssdpType != "")) {
      value_38.uuid = "";
      value_38.addr = "";
      value_38.ssdptype = "";
      netbindings.update(value_38);
      emitEvent("bNetworkBindingsChanged");
    }
    return;
  }
  let timestamp = Date.now();
  let value_34 = (timestamp - LastNetworkConnectionsUpdate) / 1000;
  clearTimeout(connectionUpdateTID);
  if (value_34 > exports.NetworkConnectionsUpdateInterval) {
    getNetworkConnections();
  } else {
    connectionUpdateTID = setTimeout(function () {
      getNetworkConnections();
    }, (exports.NetworkConnectionsUpdateInterval - value_34) * 1000);
  }
  if (arg1_36.evtName == "OnItemRemoved") {
    let value_40 = netbindings.chain().find({
      deviceid: arg1_36.iditem
    });
    if (value_40.data().length > 0) {
      value_40.remove();
      emitEvent("bNetworkBindingsChanged");
    }
    value_40 = netconnections.chain().find({
      deviceid: arg1_36.iditem
    });
    if (value_40.data().length > 0) {
      value_40.remove();
      emitEvent("bNetworkConnectionsChanged");
    }
    return;
  }
  if (arg1_36.evtName == "OnNetworkBindingRegistered") {
    cacheItemNetworkConnectionsThrottled(arg1_36.iddevice);
    cacheItemNetworkBindingsThrottled(arg1_36.iddevice);
    return;
  }
  if (arg1_36.evtName == "OnItemNameChanged") {
    return;
  }
  if (arg1_36.evtName == "OnNetworkBindingStatusChanged") {
    logger.info("OnNetworkBindingStatusChanged for " + arg1_36.iddevice + ", binding " + arg1_36.idbinding);
    let value_41 = netbindings.find({
      deviceid: arg1_36.iddevice,
      networkbindingid: arg1_36.idbinding
    })[0];
    if (value_41) {
      if (value_41.status != arg1_36.status) {
        value_41.status = arg1_36.status;
        netbindings.update(value_41);
        emitEvent("bNetworkBindingsChanged");
      }
    }
    return;
  }
  if (arg1_36.evtName == "OnNetworkBindingAddressChanged") {
    logger.info("OnNetworkBindingAddressChanged for " + arg1_36.iddevice + ", binding " + arg1_36.networkbindingid);
    let value_42 = netbindings.find({
      deviceid: arg1_36.iddevice,
      networkbindingid: arg1_36.networkbindingid
    })[0];
    if (value_42) {
      value_42.addr = arg1_36.address;
      value_42.addresstype = arg1_36.addresstype;
      value_42.uuid = arg1_36.uuid;
      value_42.ssdptype = arg1_36.ssdptype;
      netbindings.update(value_42);
      emitEvent("bNetworkBindingsChanged");
    }
    return;
  }
  if (arg1_36.evtName == "OnNetworkBindingUnregistered") {
    logger.info("OnNetworkBindingUnregistered for " + arg1_36.iddevice);
    cacheItemNetworkBindingsThrottled(arg1_36.iddevice);
    return;
  }
};
var cacheItemNetworkBindingsThrottled;
exports.cacheItemNetworkBindingsThrottled = cacheItemNetworkBindingsThrottled = _.debounceReduce(function (arg1_37) {
  logger.info("cacheItemNetworkBindingsThrottled:" + JSON.stringify(arg1_37));
  var value_43 = _.uniq(arg1_37);
  for (let value_44 of value_43) {
    getNetworkBindingsByDevice(value_44);
  }
}, 500, function (arg1_38, arg2_12) {
  return (arg1_38 || []).concat(arg2_12);
});
var cacheItemNetworkConnectionsThrottled;
exports.cacheItemNetworkConnectionsThrottled = cacheItemNetworkConnectionsThrottled = _.debounceReduce(function (arg1_39) {
  logger.info("cacheItemNetworkConnectionsThrottled:" + JSON.stringify(arg1_39));
  var value_45 = _.uniq(arg1_39);
  for (let value_46 of value_45) {
    getNetworkConnectionsByDevice(value_46);
  }
}, 500, function (arg1_40, arg2_13) {
  return (arg1_40 || []).concat(arg2_13);
});
var navCache = require("./navigatorCache.js");
var netbindingPassThroughCache = navCache.passThroughCache({
  cacheName: "netbindingPassThroughCache"
});
exports.itemNetworkBindingsReq = function (arg1_41, arg2_14) {
  arg1_41.locals.q = rh.combineQand({
    id: arg1_41.locals.deviceId
  }, arg1_41.locals.q);
  exports.NetworkBindingReq(arg1_41, arg2_14);
};
exports.NetworkBindingsReq = function (req_2, res_2) {
  var SUBSCRIPTIONCLIENT_2 = req_2.query.SUBSCRIPTIONCLIENT;
  var value_47 = req_2.baseUrl + req_2.path + JSON.stringify(_.omit(req_2.query, ["SUBSCRIPTIONCLIENT", "JWT", "Q", "QUERY"])) + JSON.stringify(req_2.locals.q);
  if (!req_2.locals.q) req_2.locals.q = {
    id: {
      $ne: -1
    }
  };
  var value_48 = req_2.locals.fl || [];
  var value_49 = rh.stringToBoolean(req_2.query.DETAILEDCHANGES);
  if (SUBSCRIPTIONCLIENT_2) {
    var value_50;
    var items_5 = [];
    netbindingPassThroughCache.start({
      cacheKey: value_47,
      req: req_2,
      res: res_2,
      setupRouteListeners: function (arg1_42) {
        var items_6 = [];
        var value_51;
        var value_52;
        var callback = function () {
          callback_3();
          if (items_5.length != 0) {
            items_5 = [];
            arg1_42(items_5);
          }
        };
        if (value_49) {
          value_51 = _.throttle(function () {
            if (items_6.length > 0) {
              var items_6_2 = items_6;
              items_6 = [];
              arg1_42(items_6_2);
            }
          }, 1000, {
            leading: false,
            trailing: true
          });
          value_52 = function (arg1_43) {
            if (!Array.isArray(arg1_43.result)) arg1_43.result = [arg1_43.result];
            for (let value_53 of arg1_43.result) {
              let value_54 = _.omit(_.clone(value_53), ["$loki", "meta"]);
              if (value_48 && Array.isArray(value_48) && value_48.length > 0) value_54 = rh.filterItems(value_54, value_48);
              if (arg1_43.operation == "insert") {
                value_54.operation = arg1_43.operation;
                value_54.compareStatus = "changed";
              }
              if (arg1_43.operation == "update") {
                value_54.operation = arg1_43.operation;
                value_54.compareStatus = "changed";
              }
              if (arg1_43.operation == "delete") {
                value_54.operation = arg1_43.operation;
                value_54.compareStatus = "changed";
              }
              items_6.push(value_54);
            }
            value_51();
          };
        } else {
          value_51 = _.throttle(function () {
            if (items_6.length > 0) {
              var items_7 = value_50.data().map(arg1_44 => {
                return _.omit(arg1_44, ["$loki", "meta"]);
              });
              if (value_48 && Array.isArray(value_48) && value_48.length > 0) items_7 = rh.filterItems(items_7, value_48);
              let value_55 = rh.compareObjects(items_5, items_7);
              if (value_55.length > 0) {
                items_5 = JSON.parse(JSON.stringify(items_7));
                arg1_42(value_55);
              }
              items_6 = [];
            }
          }, 1000, {
            leading: false,
            trailing: true
          });
          value_52 = function (arg1_45) {
            items_6.push(arg1_45);
            value_51();
          };
        }
        let callback_3 = function () {
          netbindings.removeDynamicView(value_47);
          value_50 = netbindings.addDynamicView(value_47, {
            emitUpdates: true
          });
          value_50.applyFind(req_2.locals.q);
          value_50.on("insert", value_52);
          value_50.on("update", value_52);
          value_50.on("delete", value_52);
        };
        callback_3();
        netbindings.on("clear", callback);
        var callback_2 = function () {
          netbindings.removeDynamicView(value_47);
          value_50.removeListener("insert", value_52);
          value_50.removeListener("update", value_52);
          value_50.removeListener("delete", value_52);
          netbindings.removeListener("clear", callback);
        };
        return callback_2;
      },
      initCallback: function (arg1_46) {
        let items_8 = value_50.data().map(arg1_47 => {
          return _.omit(arg1_47, ["$loki", "meta"]);
        });
        if (value_48 && Array.isArray(value_48) && value_48.length > 0) items_8 = rh.filterItems(items_8, value_48);
        items_5 = items_5 = JSON.parse(JSON.stringify(items_8));
        arg1_46(items_8);
      }
    });
  } else {
    let items_9 = netbindings.find(req_2.locals.q).map(arg1_48 => {
      return _.omit(arg1_48, ["$loki", "meta"]);
    });
    if (value_48 && Array.isArray(value_48) && value_48.length > 0) items_9 = rh.filterItems(items_9, value_48);
    res_2.send(items_9);
  }
};
var netconnectionPassThroughCache = navCache.passThroughCache({
  cacheName: "netconnectionPassThroughCache"
});
exports.itemNetworkConnectionsReq = function (arg1_49, arg2_15) {
  arg1_49.locals.q = rh.combineQand({
    id: arg1_49.locals.deviceId
  }, arg1_49.locals.q);
  exports.NetworkConnectionsReq(arg1_49, arg2_15);
};
exports.NetworkConnectionsReq = function (req_3, res_3) {
  var SUBSCRIPTIONCLIENT_3 = req_3.query.SUBSCRIPTIONCLIENT;
  var value_56 = req_3.baseUrl + req_3.path + JSON.stringify(_.omit(req_3.query, ["SUBSCRIPTIONCLIENT", "JWT", "Q", "QUERY"])) + JSON.stringify(req_3.locals.q);
  if (!req_3.locals.q) req_3.locals.q = {
    id: {
      $ne: -1
    }
  };
  var value_57 = req_3.locals.fl || [];
  var value_58 = rh.stringToBoolean(req_3.query.DETAILEDCHANGES);
  if (SUBSCRIPTIONCLIENT_3) {
    var value_59;
    var items_10 = [];
    netconnectionPassThroughCache.start({
      cacheKey: value_56,
      req: req_3,
      res: res_3,
      setupRouteListeners: function (arg1_50) {
        var items_11 = [];
        var value_60;
        var value_61;
        var callback_4 = function () {
          callback_6();
          if (items_10.length != 0) {
            items_10 = [];
            arg1_50(items_10);
          }
        };
        if (value_58) {
          value_60 = _.throttle(function () {
            if (items_11.length > 0) {
              var items_11_2 = items_11;
              items_11 = [];
              arg1_50(items_11_2);
            }
          }, 1000, {
            leading: false,
            trailing: true
          });
          value_61 = function (arg1_51) {
            if (!Array.isArray(arg1_51.result)) arg1_51.result = [arg1_51.result];
            for (let value_62 of arg1_51.result) {
              let value_63 = _.omit(_.clone(value_62), ["$loki", "meta"]);
              if (value_57 && Array.isArray(value_57) && value_57.length > 0) value_63 = rh.filterItems(value_63, value_57);
              if (arg1_51.operation == "insert") {
                value_63.operation = arg1_51.operation;
                value_63.compareStatus = "changed";
              }
              if (arg1_51.operation == "update") {
                value_63.operation = arg1_51.operation;
                value_63.compareStatus = "changed";
              }
              if (arg1_51.operation == "delete") {
                value_63.operation = arg1_51.operation;
                value_63.compareStatus = "changed";
              }
              items_11.push(value_63);
            }
            value_60();
          };
        } else {
          value_60 = _.throttle(function () {
            if (items_11.length > 0) {
              var items_12 = value_59.data().map(arg1_52 => {
                return _.omit(arg1_52, ["$loki", "meta"]);
              });
              if (value_57 && Array.isArray(value_57) && value_57.length > 0) items_12 = rh.filterItems(items_12, value_57);
              let value_64 = rh.compareObjects(items_10, items_12);
              if (value_64.length > 0) {
                items_10 = JSON.parse(JSON.stringify(items_12));
                arg1_50(value_64);
              }
              items_11 = [];
            }
          }, 1000, {
            leading: false,
            trailing: true
          });
          value_61 = function (arg1_53) {
            items_11.push(arg1_53);
            value_60();
          };
        }
        let callback_6 = function () {
          netconnections.removeDynamicView(value_56);
          value_59 = netconnections.addDynamicView(value_56, {
            emitUpdates: true
          });
          value_59.applyFind(req_3.locals.q);
          value_59.on("insert", value_61);
          value_59.on("update", value_61);
          value_59.on("delete", value_61);
        };
        callback_6();
        netconnections.on("clear", callback_4);
        var callback_5 = function () {
          netconnections.removeDynamicView(value_56);
          value_59.removeListener("insert", value_61);
          value_59.removeListener("update", value_61);
          value_59.removeListener("delete", value_61);
          netconnections.removeListener("clear", callback_4);
        };
        return callback_5;
      },
      initCallback: function (arg1_54) {
        let items_13 = value_59.data().map(arg1_55 => {
          return _.omit(arg1_55, ["$loki", "meta"]);
        });
        if (value_57 && Array.isArray(value_57) && value_57.length > 0) items_13 = rh.filterItems(items_13, value_57);
        items_10 = items_10 = JSON.parse(JSON.stringify(items_13));
        arg1_54(items_13);
      }
    });
  } else {
    let items_14 = netbindings.find(req_3.locals.q).map(arg1_56 => {
      return _.omit(arg1_56, ["$loki", "meta"]);
    });
    if (value_57 && Array.isArray(value_57) && value_57.length > 0) items_14 = rh.filterItems(items_14, value_57);
    res_3.send(items_14);
  }
};
function setupRoutes() {
  router.get("/api/v1/loki/netbindings", rh.requireAuth("/director-readonly"), rh.parseQ, exports.NetworkBindingsReq);
  router.get("/api/v1/loki/netbindings/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/api/v1/loki/:id([0-9]+)/netbindings", rh.requireAuth("/director-readonly"), director.checkDeviceId, rh.parseQ, exports.itemNetworkBindingsReq);
  router.get("/api/v1/loki/:id([0-9]+)/netbindings/html", rh.requireAuth("/director-readonly"), director.checkDeviceId, rh.genericSubscription);
  router.get("/api/v1/loki/netconnections", rh.requireAuth("/director-readonly"), rh.parseQ, exports.NetworkConnectionsReq);
  router.get("/api/v1/loki/netconnections/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/api/v1/loki/:id([0-9]+)/netconnections", rh.requireAuth("/director-readonly"), director.checkDeviceId, rh.parseQ, exports.itemNetworkConnectionsReq);
  router.get("/api/v1/loki/:id([0-9]+)/netconnections/html", rh.requireAuth("/director-readonly"), director.checkDeviceId, rh.genericSubscription);
}
