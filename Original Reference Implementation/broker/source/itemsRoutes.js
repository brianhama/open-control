// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var Promise = require("bluebird");
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var async = require("async");
var sift = require("sift");
var Path = require("path");
var url = require("url");
const Joi = require("joi");
var rh = require("./routeHelper.js");
var ph = require("./programmingHelper.js");
var variablesHelper = require("./variablesHelper.js");
var fs = Promise.promisifyAll(require("fs-extra"));
var NodeCache = require("node-cache");
const stats = require("./stats.js");
var director = null;
var bindingManager = null;
var networkBindingManager = null;
var sysman = null;
var driverWatcher = null;
var ev = null;
var logger = null;
var driver = null;
var dsc;
var itemsReqCache = new NodeCache({
  useClones: false,
  stdTTL: 60 * 60,
  checkperiod: 120
});
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  driverWatcher = require("./driverWatcher");
  sysman = require("./sysman");
  logger = require("./logger");
  driver = require("./driver");
  bindingManager = require("./bindingManager.js");
  networkBindingManager = require("./networkBindingManager.js");
  dsc = director.sendCommandPromise;
  ph.init();
  variablesHelper.init();
  exports.itemVariablesReq = variablesHelper.itemVariablesReq;
  exports.tileAggregateReq = variablesHelper.tileAggregateReq;
  exports.siftAndParseVariables = variablesHelper.siftAndParseVariables;
  director.on("bProjectParsedByBroker", function () {
    logger.info("Project re-parsed.  Flushing items request cache.");
    itemsReqCache.flushAll();
  });
  director.on("bItemUpdated", function () {
    itemsReqCache.flushAll();
  });
  director.on("bItemInserted", function () {
    itemsReqCache.flushAll();
  });
  director.on("bItemDeleted", function () {
    itemsReqCache.flushAll();
  });
  setupRoutes();
  return router;
};
function setupRoutes() {
  function helper(arg1) {
    var value_7 = {};
    if (arg1.protocolId && arg1.id != arg1.protocolId) {
      var value_8 = director.ItemTableIndexedByDevice[arg1.protocolId];
      if (value_8 && value_8.bindingTypes && value_8.bindingTypes.indexOf("BT_NETWORK") != -1) value_7.network = true;
      if (value_8 && value_8.bindingTypes && value_8.bindingTypes.indexOf("BT_CONTROL") != -1) value_7.bindings = true;
    }
    if (director.ItemHasVariables[arg1.id]) value_7.variables = true;
    if (arg1.hasProperties) value_7.properties = true;
    if (arg1.bindingTypes && arg1.bindingTypes.indexOf("BT_NETWORK") != -1) value_7.network = true;
    if (!arg1.allControlBindingsHidden) if (arg1.bindingTypes && (arg1.bindingTypes.indexOf("BT_AUDIO") != -1 || arg1.bindingTypes.indexOf("BT_VIDEO") != -1 || arg1.bindingTypes.indexOf("BT_CONTROL") != -1 || arg1.bindingTypes.indexOf("BT_ROOM_CONTROL") != -1)) value_7.bindings = true;
    if (arg1.type != 2 && arg1.type != 3 && arg1.type != 4) value_7.commands = true;
    if (arg1.proxy) {
      if (typeof arg1.proxy == "string" && arg1.proxy.substr(0, 11) == "control4_hc" || arg1.proxy == "controller") value_7.zigbee = true;
    }
    return value_7;
  }
  function helper_2(arg1_2, arg2, arg3, arg4) {
    if (typeof arg3 == "undefined") return;
    var value_9 = _.cloneDeep(arg3);
    var arg2_2 = arg2;
    if (arg2.indexOf(String(value_9.id)) == -1) arg2_2 = rh.stripTrailingSlash(arg2) + "/" + value_9.id;
    var value_10 = helper(value_9);
    if (!value_9.URIs) value_9.URIs = {};
    if (value_10 && value_10.variables) value_9.URIs.variables = rh.stripTrailingSlash(arg2_2) + "/variables";
    if (value_10 && value_10.properties) value_9.URIs.properties = rh.stripTrailingSlash(arg2_2) + "/properties";
    if (value_10 && value_10.network) value_9.URIs.network = rh.stripTrailingSlash(arg2_2) + "/network";
    if (value_10 && value_10.bindings) value_9.URIs.bindings = rh.stripTrailingSlash(arg2_2) + "/bindings";
    if (value_10 && value_10.commands) value_9.URIs.commands = rh.stripTrailingSlash(arg2_2) + "/commands";
    if (value_10 && value_10.zigbee) value_9.URIs.zigbee = rh.stripTrailingSlash(arg2_2) + "/zigbee";
    if (Object.keys(value_9.URIs).length == 0) delete value_9.URIs;
    var value_11 = rh.filterItem(value_9, arg4);
    if (Object.keys(value_11).length != 0) arg1_2.push(value_11);
  }
  exports.getItemsReq = function (req_2, res_2, arg3_2, arg4_2) {
    var value_12 = JSON.stringify(_.omit(req_2.query, "JWT")) + JSON.stringify(arg3_2);
    if (arg4_2) value_12 += arg4_2;
    itemsReqCache.get(value_12, function (arg1_3, arg2_3) {
      if (!arg2_3) {
        var fl_2 = req_2.locals.fl;
        var value_13 = false;
        arg4_2 = Number(arg4_2);
        if (!isNaN(arg4_2)) {
          var value_14 = {
            id: Number(arg4_2)
          };
          if (typeof arg3_2 != "undefined") arg3_2 = {
            $and: [arg3_2, value_14]
          }; else arg3_2 = value_14;
          value_13 = true;
        }
        var value_15 = value_15 = rh.loadQ(arg3_2, director.ItemTable);
        var value_16 = null;
        var SUBSCRIPTIONCLIENT_2 = req_2.query.SUBSCRIPTIONCLIENT;
        if (SUBSCRIPTIONCLIENT_2) {
          var value_17 = JSON.parse(JSON.stringify(director.ItemTableIndexedByDevice));
          value_16 = ev.addSubscription({
            route: req_2.baseUrl + req_2.path,
            url: req_2.originalUrl
          });
          var subscriptionId_2 = value_16.initSubscription(req_2);
          value_16.addEvent({
            OnSystemEvent: "OnProjectClear"
          });
          value_16.addEvent("bItemInserted");
          value_16.addEvent("bItemUpdated");
          value_16.addEvent("bItemDeleted");
          var callback_7 = function () {
            var value_20 = rh.compareObjects(value_17, director.ItemTableIndexedByDevice, function (arg1_4) {
              return rh.filterItem(arg1_4, fl_2);
            });
            if (Array.isArray(value_20) && value_20.length == 0) return;
            var value_21;
            var items_2 = [];
            value_21 = rh.loadQ(arg3_2, value_20);
            _.each(value_21, function (arg1_5) {
              if (arg1_5.compareStatus == "removed") {
                items_2.push({
                  id: arg1_5.id,
                  compareStatus: "removed"
                });
              }
              if (arg1_5.compareStatus == "changed") {
                let items_3 = [];
                helper_2(items_3, req_2.baseUrl + req_2.path, arg1_5, fl_2);
                if (items_3[0]) items_2.push(items_3[0]);
              }
              if (arg1_5.compareStatus == "added") {
                let items_4 = [];
                helper_2(items_4, req_2.baseUrl + req_2.path, arg1_5, fl_2);
                if (items_4[0]) items_2.push(items_4[0]);
              }
            });
            if (items_2.length > 0) value_16.emitToClient(items_2);
            value_17 = JSON.parse(JSON.stringify(director.ItemTableIndexedByDevice));
          };
          var value_18 = _.throttle(callback_7, 1000, {
            leading: false,
            trailing: true
          });
          value_16.on("bItemInserted", function () {
            logger.info("items sub watching bItemInserted");
            callback_7();
          });
          value_16.on("bItemRenamed", function () {
            logger.info("items sub watching bItemRenamed");
            callback_7();
          });
          value_16.on("bItemUpdated", function () {
            logger.info("items sub watching bItemUpdated");
            value_18();
          });
          value_16.on("bItemDeleted", function () {
            logger.info("items sub watching bItemDeleted");
            callback_7();
          });
          value_16.on("OnSystemEvent", function (arg1_6) {
            if (arg1_6.evtName == "OnProjectClear") {
              var items_5 = [];
              _.each(value_17, function (arg1_7, arg2_4) {
                items_5.push({
                  id: arg1_7.id,
                  compareStatus: "removed"
                });
              });
              value_17 = {};
              if (items_5.length > 0) value_16.emitToClient(items_5);
            }
          });
          value_16.on("end", function () {});
          value_16.on("start", function () {
            var items_6 = [];
            _.each(value_15, function (arg1_8) {
              helper_2(items_6, req_2.baseUrl + req_2.path, arg1_8, fl_2);
            });
            if (value_13) {
              if (items_6.length > 0) value_16.emitToClient(items_6); else value_16.emitToClient({
                error: "Item(s) not found"
              });
            } else {
              value_16.emitToClient(items_6, 200);
            }
          });
          value_16.init(SUBSCRIPTIONCLIENT_2);
          res_2.send({
            subscriptionId: subscriptionId_2
          });
        } else {
          var items = [];
          _.each(value_15, function (arg1_9) {
            helper_2(items, req_2.baseUrl + req_2.path, arg1_9, fl_2);
          });
          var value_19;
          if (value_13) {
            if (items.length > 0) value_19 = items; else {
              if (value_15.length > 0) value_19 = []; else res_2.status(404).send({
                error: "item not found"
              });
            }
          } else {
            value_19 = items;
          }
          if (value_19) {
            res_2.status(200).send(value_19);
            itemsReqCache.set(value_12, JSON.stringify(value_19, null, 1), function (arg1_10, arg2_5) {
              logger.info("added ", req_2.originalUrl, " to items request cache.");
            });
          }
        }
      } else {
        logger.info("items request cache hit ", req_2.originalUrl);
        res_2.header({
          "content-type": "application/json"
        });
        res_2.send(arg2_3);
      }
    });
  };
  router.get("/api/v1/items", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_3, res_3) {
    exports.getItemsReq(req_3, res_3, req_3.locals.q, undefined);
  });
  router.get("/api/v1/items/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/api/v1/items/htmltree", rh.requireAuth("/director-readonly"), function (req_4, res_4) {
    res_4.locals.query = req_4.query;
    res_4.render("allItemstree", {
      title: "All Items Tree",
      open: "<*",
      close: "*>"
    });
  });
  router.get("/api/v1/items/code_items", rh.requireAuth("/director-readonly"), function (req_5, res_5) {
    director.getAllCodeItems(function (arg1_11, arg2_6) {
      if (arg1_11) res_5.status(400).send({
        error: arg1_11
      }); else res_5.send(arg2_6);
    });
  });
  router.get("/api/v1/items/:id/events/:eventId/code_items", function (req_6, res_6) {
    director.getCodeItemsAsync(req_6.params.id, req_6.params.eventId).then(function (arg1_12) {
      res_6.send(arg1_12);
    });
  });
  router.get("/api/v1/items/network", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_7, res_7) {
    value_5(req_7, res_7, req_7.locals.q, undefined);
  });
  router.get("/api/v1/items/network/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/api/v1/items/network/ip", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_8, res_8) {
    var value_22 = rh.combineQand(req_8.locals.q, {
      $or: [{
        "connections.type": 1
      }, {
        "connections.type": 2
      }]
    });
    value_5(req_8, res_8, value_22, undefined);
  });
  router.get("/api/v1/items/network/ip/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/api/v1/items/network/zigbee", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_9, res_9) {
    var value_23 = rh.combineQand(req_9.locals.q, {
      "connections.type": 3
    });
    value_5(req_9, res_9, value_23, undefined);
  });
  router.get("/api/v1/items/network/zigbee/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/api/v1/items/network/zwave", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_10, res_10) {
    var value_24 = rh.combineQand(req_10.locals.q, {
      "connections.type": 8
    });
    value_5(req_10, res_10, value_24, undefined);
  });
  router.get("/api/v1/items/network/zwave/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  var value_2 = 0;
  var value_3 = null;
  var navigatorCache = require("./navigatorCache.js");
  var value_4 = navigatorCache.passThroughCache({
    cacheName: "networkPassThroughCache"
  });
  var value_5 = exports.getNetwork = function (req_11, res_11, arg3_3, arg4_3) {
    var fl_3 = req_11.locals.fl;
    var value_25 = {};
    var value_26 = {};
    var items_7 = [];
    var value_27 = null;
    var value_28 = null;
    var value_29 = true;
    if (typeof req_11.query.ZIGBEEDETAILS != "undefined") value_29 = rh.stringToBoolean(req_11.query.ZIGBEEDETAILS);
    var number_2 = Number(rh.getOptionalQueryParam(req_11.query.CHECKFREQUENCY, 30000));
    var value_30 = rh.stringToBoolean(req_11.query.ZIGBEEONINITIALRESPONSE);
    var SUBSCRIPTIONCLIENT_3 = req_11.query.SUBSCRIPTIONCLIENT;
    var value_31 = null;
    var value_32 = false;
    if (arg4_3 != "" && !isNaN(Number(arg4_3))) {
      var number_3 = Number(arg4_3);
      if (number_3 != null) {
        value_28 = director.ItemTableIndexedByDevice[number_3];
        if (value_28) {
          value_27 = value_28.protocolId;
          arg3_3 = rh.combineQand(arg3_3, {
            $or: [{
              id: number_3
            }, {
              protocolId: number_3
            }]
          });
        } else {
          res_11.status(404).send({
            error: "item not found"
          });
          return;
        }
        if (!value_27) value_27 = -1;
      }
    }
    var callback_8 = function (arg1_13) {
      clearTimeout(value_3);
      if (!arg1_13) {
        director.once("bZigbeeGotAllNodes", function () {
          logger.info("got zigbee nodes; starting zigbee timer again. Listeners: ", value_2);
          clearTimeout(value_3);
          if (value_2 > 0) {
            value_3 = setTimeout(function () {
              callback_8();
            }, number_2);
          }
        });
      }
      director.getZigbeeNodeInfo();
    };
    var callback_9 = function (arg1_14) {
      var value_34 = {};
      var ItemTableIndexedByDevice_2 = director.ItemTableIndexedByDevice;
      let value_42 = networkBindingManager.netconnections.chain().find({
        deviceid: {
          $ne: undefined
        }
      }).simplesort("deviceid").data({
        removeMeta: true
      });
      let value_43 = null;
      networkBindingManager.parseNetworkConnections(value_42);
      for (let value_44 of value_42) {
        if (value_43 != value_44.deviceid) {
          value_43 = value_44.deviceid;
          if (typeof value_34[value_43] == "undefined") value_34[value_43] = {
            name: null,
            id: null,
            protocolName: null,
            protocolId: null,
            roomName: null,
            roomId: null,
            bindings: [],
            connections: []
          };
          var value_35 = value_34[value_43];
          var value_36 = sift({
            protocolId: value_43
          }, _.values(value_25))[0];
          if (value_36 && typeof value_36.zigbee != "undefined") {
            value_35.zigbee = value_36.zigbee;
          }
          var value_37 = director.Items.projectItems.find({
            protocolId: value_43,
            proxyOrder: 1
          })[0];
          if (value_37) {
            value_35.name = value_37.name;
            value_35.id = value_37.id;
          }
          if (ItemTableIndexedByDevice_2[value_43]) {
            value_35.roomName = ItemTableIndexedByDevice_2[value_43].roomName;
            value_35.roomId = ItemTableIndexedByDevice_2[value_43].roomId;
            value_35.protocolName = ItemTableIndexedByDevice_2[value_43].name;
          } else {
            stats.increment("missing_connection_item_" + value_43);
          }
          value_35.protocolId = value_43;
        }
        var value_38 = _.isEmpty(value_44.address) ? "" : value_44.address;
        var value_39 = {
          protocolId: value_43,
          address: value_38,
          isLocalhost: value_44.isLocalhost,
          port: value_44.port,
          online: value_44.state == 1 ? true : false,
          type: value_44.type,
          typeName: rh.AddressTypeStrings[value_44.type]
        };
        value_35.connections.push(value_39);
      }
      let value_45 = networkBindingManager.netbindings.chain().find({
        deviceid: {
          $ne: undefined
        }
      }).simplesort("deviceid").data({
        removeMeta: true
      });
      value_43 = null;
      for (let value_46 of value_45) {
        if (value_43 != value_46.deviceid) {
          value_43 = value_46.deviceid;
          if (typeof value_34[value_43] == "undefined") value_34[value_43] = {
            name: null,
            id: null,
            protocolName: null,
            protocolId: null,
            roomName: null,
            roomId: null,
            bindings: [],
            connections: []
          };
          var value_35 = value_34[value_43];
          var value_36 = sift({
            protocolId: value_43
          }, _.values(value_25))[0];
          if (value_36 && typeof value_36.zigbee != "undefined") value_35.zigbee = value_36.zigbee;
          var value_37 = director.Items.projectItems.find({
            protocolId: value_43,
            proxyOrder: 1
          })[0];
          if (value_37) {
            value_35.name = value_37.name;
          }
          if (ItemTableIndexedByDevice_2[value_43]) {
            value_35.roomName = ItemTableIndexedByDevice_2[value_43].roomName;
            value_35.roomId = ItemTableIndexedByDevice_2[value_43].roomId;
            value_35.protocolName = ItemTableIndexedByDevice_2[value_43].name;
          } else {
            logger.warn("Unknown device ID ", value_43, " in the network bindings table.");
          }
          value_35.protocolId = value_43;
        }
        var value_38 = _.isEmpty(value_46.addr) ? "" : value_46.addr;
        var value_39 = {};
        var value_40 = {};
        if (value_36) {
          value_40 = sift({
            networkBindingId: value_46.networkbindingid
          }, value_36.bindings)[0];
          if (value_46.addresstype == rh.AddressType.AT_ZIGBEE && value_38 == "") {
            var value_41 = sift({
              networkBindingId: value_46.networkbindingid
            }, value_36.zigbee)[0];
            if (value_41) value_36.zigbee.splice(value_36.zigbee.indexOf(value_41), 1);
          }
        }
        value_39 = {
          address: value_38,
          isLocalhost: value_46.isLocalhost,
          uuid: value_46.uuid,
          networkBindingId: value_46.networkbindingid,
          ssdpType: value_46.ssdptype,
          online: value_46.status == "online" ? true : false,
          type: value_46.addresstype,
          typeName: rh.AddressTypeStrings[value_46.addresstype]
        };
        value_35.bindings.push(value_39);
      }
      _.each(value_34, function (arg1_15, arg2_7) {
        arg1_15.connections = _.sortBy(arg1_15.connections, "port");
        arg1_15.bindings = _.sortBy(arg1_15.bindings, "address");
      });
      callback_11(value_34);
      logger.info("updating w/ znode data");
      helper_20(value_34);
      value_25 = value_34;
      arg1_14(_.toArray(value_34));
    };
    function helper_19(value_26Arg, arg2_8, arg3_4) {
      let value_49 = networkBindingManager.netbindings.chain().find({
        addresstype: rh.AddressType.AT_ZIGBEE
      }).simplesort("deviceid").data({
        removeMeta: true
      });
      var value_47 = null;
      for (let value_50 of value_49) {
        if (value_47 != value_50.deviceid) {
          value_47 = value_50.deviceid;
          var value_48 = value_26Arg[value_50.addr];
          if (typeof value_48 != "undefined") {
            value_48.networkBindingId = value_50.networkbindingid;
            value_48.ssdpType = value_50.ssdptype;
            value_48.uuid = value_50.uuid;
            value_48.type = value_50.addresstype;
            value_48.typeName = rh.AddressTypeStrings[value_50.addresstype];
          }
        }
      }
      if (arg2_8) {
        value_26 = value_26Arg;
      } else {
        _.merge(value_26, value_26Arg);
      }
      arg3_4();
    }
    function helper_20(arg1_16) {
      _.each(arg1_16, function (arg1_17) {
        var number_4 = Number(arg1_17.id);
        _.each(arg1_17.bindings, function (arg1_18, arg2_9) {
          if (typeof value_26[arg1_18.address] != "undefined") {
            if (typeof arg1_17.zigbee == "undefined") arg1_17.zigbee = [];
            var value_51 = sift({
              address: arg1_18.address
            }, arg1_17.zigbee)[0];
            var value_52 = arg1_17.zigbee.indexOf(value_51);
            if (value_52 != -1) arg1_17.zigbee[value_52] = value_26[arg1_18.address]; else arg1_17.zigbee.push(value_26[arg1_18.address]);
          }
        });
      });
    }
    var callback_10 = function (arg1_19) {
      if (director.DeviceZServersTable.length == 0) {
        logger.info("no zservers online.  not querying for zigbee device status.");
        arg1_19();
        return;
      }
      callback_8(true);
      var value_53 = rh.onWithTimeout(director, "bZigbeeGotAllNodes", function (arg1_20) {
        helper_19(arg1_20, true, function () {
          helper_20(value_25);
          arg1_19(null);
        });
        value_53({
          clear: true,
          removeListener: true
        });
      }, function (arg1_21) {
        arg1_19({
          error: "Error getting zigbee details. (" + arg1_21 + ")"
        });
      }, 20000);
    };
    var callback_11 = function (arg1_22) {
      _.each(arg1_22, function (arg1_23) {
        var value_54 = false;
        _.each(arg1_23.bindings, function (arg1_24) {
          value_54 = value_54 || arg1_24.online;
        });
        _.each(arg1_23.connections, function (arg1_25) {
          value_54 = value_54 || arg1_25.online;
        });
        _.each(arg1_23.zigbee, function (arg1_26) {
          value_54 = value_54 || arg1_26.online;
        });
        arg1_23.aggregateOnline = value_54;
      });
    };
    var callback_12 = function (arg1_27) {
      var value_55 = {};
      async.series([function (arg1_28) {
        callback_9(function (value_55Arg) {
          value_55 = value_55Arg;
          arg1_28();
        });
      }, function (arg1_29) {
        if (value_30 && value_29) {
          callback_10(arg1_29);
        } else arg1_29();
      }], function (arg1_30, arg2_10) {
        arg1_27(null, value_55);
      });
    };
    var callback_13 = function (arg1_31, items_7Arg, arg3_5) {
      if (arg3_3) items_7Arg = rh.loadQ(arg3_3, items_7Arg);
      var items_7Arg_2 = items_7Arg;
      if (arg1_31 != null) {
        items_7Arg_2 = rh.compareObjects(arg1_31, items_7Arg, function (arg1_32) {
          return rh.filterItem(arg1_32, fl_3);
        });
      }
      if (items_7Arg_2.length > 0 || arg1_31 == null) {
        var value_56 = rh.filterItems(items_7Arg_2, fl_3);
        items_7 = items_7Arg;
        arg3_5(value_56);
      }
    };
    var value_33 = req_11.baseUrl + req_11.path + JSON.stringify(_.omit(req_11.query, ["SUBSCRIPTIONCLIENT", "JWT"]));
    if (SUBSCRIPTIONCLIENT_3) {
      value_4.start({
        cacheKey: value_33,
        req: req_11,
        res: res_11,
        setupRouteListeners: function (arg1_33) {
          let value_57, value_58, value_59, value_60;
          callback_12(function (arg1_34, value_25Arg) {
            value_25 = value_25Arg;
            if (arg3_3) value_25Arg = rh.loadQ(arg3_3, value_25Arg);
            if (arg1_34) {
              res_11.status(400).send({
                error: arg1_34.message
              });
              return;
            }
            value_58 = function () {
              logger.info("bNetworkConnectionsChanged for sub ", SUBSCRIPTIONCLIENT_3);
              callback_9(function (arg1_35) {
                helper_20(arg1_35);
                callback_11(arg1_35);
                callback_13(items_7, arg1_35, arg1_33);
              });
            };
            director.on("bNetworkConnectionsChanged", value_58);
            value_57 = function (arg1_36) {
              logger.info("bNetworkBindingsChanged for sub ", SUBSCRIPTIONCLIENT_3);
              callback_9(function (arg1_37) {
                helper_20(arg1_37);
                callback_11(arg1_37);
                callback_13(items_7, arg1_37, arg1_33);
              });
            };
            director.on("bNetworkBindingsChanged", value_57);
            value_59 = function (arg1_38) {
              var value_61 = _.cloneDeep(_.toArray(value_25));
              helper_19(arg1_38, true, function () {
                helper_20(value_61);
                callback_11(value_61);
                callback_13(items_7, value_61, arg1_33);
              });
            };
            director.on("bZigbeeGotAllNodes", value_59);
            value_60 = function (arg1_39) {
              var value_62 = _.cloneDeep(_.toArray(value_25));
              helper_19(arg1_39, false, function () {
                helper_20(value_62);
                callback_11(value_62);
                callback_13(items_7, value_62, arg1_33);
              });
            };
            director.on("bZigbeeNodesChanged", value_60);
            if (value_29) {
              value_2++;
              if (!value_30) {
                logger.info("Gettiing zigbee details after delay.");
                value_3 = setTimeout(callback_8, 0);
              } else {
                value_3 = setTimeout(callback_8, number_2);
              }
            }
          });
          var callback_14 = function () {
            director.removeListener("bZigbeeGotAllNodes", value_59);
            director.removeListener("bZigbeeNodesChanged", value_60);
            director.removeListener("bNetworkBindingsChanged", value_57);
            director.removeListener("bNetworkConnectionsChanged", value_58);
            if (value_29) {
              value_2--;
              if (value_2 == 0) {
                logger.info("Ending Zigbee Interval Timer. Listeners: " + value_2);
                clearTimeout(value_3);
              }
            }
          };
          return callback_14;
        },
        initCallback: function (arg1_40) {
          callback_12(function (arg1_41, value_25Arg_2) {
            value_25 = value_25Arg_2;
            if (arg3_3) {
              value_25Arg_2 = rh.loadQ(arg3_3, value_25Arg_2);
            }
            callback_11(value_25Arg_2);
            callback_13(null, value_25Arg_2, arg1_40);
          });
        }
      });
    } else {
      callback_12(function (arg1_42, arg2_11) {
        if (arg3_3) arg2_11 = rh.loadQ(arg3_3, arg2_11);
        if (arg1_42) {
          res_11.status(400).send({
            error: arg1_42.message
          });
          return;
        }
        callback_11(arg2_11);
        if (arg3_3) arg2_11 = rh.loadQ(arg3_3, arg2_11);
        res_11.send(rh.filterItems(arg2_11, fl_3));
      });
    }
  };
  router.get("/api/v1/items/rawitems", rh.requireAuth("/director-readonly"), function (req_12, res_12) {
    res_12.send(director.ItemTable);
  });
  router.get("/api/v1/items/rawvariables", rh.requireAuth("/director-readonly"), function (req_13, res_13) {
    res_13.send(director.VariablesTable);
  });
  router.get("/api/v1/items/bindings", rh.parseQ, rh.requireAuth("/director-readonly"), bindingManager.avBindingReq);
  router.get("/api/v1/items/bindings/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/api/v1/items/bindings/:inputoutput", rh.requireAuth("/director-readonly"), function (req_14, res_14) {
    var value_63 = String(req_14.params.inputoutput).toLowerCase();
    var value_64 = {};
    _.each(bindingManager.avbindings.data, function (arg1_43) {
      if (arg1_43.inputoutput.toLowerCase() == value_63) {
        if (typeof value_64[arg1_43.bindingClass] == "undefined") value_64[arg1_43.bindingClass] = 1; else value_64[arg1_43.bindingClass]++;
      }
    });
    res_14.send(value_64);
  });
  var navigatorCache = require("./navigatorCache.js");
  var value_6 = navigatorCache.passThroughCache({
    cacheName: "data_to_ui"
  });
  exports.subscribeDataToUI = function (req_15, arg2_12, arg3_6) {
    if (!arg3_6) {
      var ID_2 = req_15.query.ID;
      if (ID_2) {
        arg3_6 = _.map(ID_2 ? ID_2.split(",") : null, function (arg1_44) {
          return Number(arg1_44);
        });
      }
    }
    var fl_4 = req_15.locals.fl;
    if (req_15.locals.q) {
      var value_65 = req_15.locals.q || ({});
      var value_66 = sift(value_65, director.ItemTable);
      if (arg3_6) arg3_6 = _.intersection(arg3_6, _.map(value_66, "id")); else arg3_6 = _.map(value_66, "id");
    }
    if (!arg3_6) {
      arg3_6 = "any";
    }
    var value_67 = null;
    if (req_15.query.MESSAGEFILTERQ) {
      try {
        value_67 = rh.getQFromString(req_15.query.MESSAGEFILTERQ);
      } catch (error_2) {
        arg2_12.status(400).send({
          error: "Unable to parse messagefilter query parameter. " + error_2.message
        });
        return;
      }
    }
    var value_68 = "OnDataToUI";
    if (req_15.query.XML) value_68 = "OnDataToUIRaw";
    var value_69 = true;
    if (req_15.query.hasOwnProperty("PARSEXML")) {
      value_69 = rh.stringToBoolean(req_15.query.PARSEXML);
    }
    var SUBSCRIPTIONCLIENT_4 = req_15.query.SUBSCRIPTIONCLIENT;
    var fl_5 = req_15.locals.fl;
    var value_70 = req_15.baseUrl + req_15.path + JSON.stringify(_.omit(req_15.query, ["SUBSCRIPTIONCLIENT", "JWT"]));
    value_6.start({
      cacheKey: value_70,
      req: req_15,
      res: arg2_12,
      setupRouteListeners: function (arg1_45) {
        var items_8 = [];
        var value_71 = _.throttle(function () {
          if (items_8.length > 0) {
            var items_8_2 = items_8;
            items_8 = [];
            if (value_69) {
              items_8_2 = rh.parseXMLinJSON(JSON.parse(JSON.stringify(items_8_2)));
            }
            if (value_67) {
              var value_72 = sift(value_67, items_8_2);
              if (Array.isArray(value_72) && value_72.length > 0) {
                arg1_45(value_72);
              }
            } else arg1_45(items_8_2);
          }
        }, 200, {
          leading: true,
          trailing: true
        });
        var callback_15 = function (arg1_46) {
          var value_73 = rh.filterItem(arg1_46, fl_5);
          if (Object.keys(value_73).length > 0) {
            items_8.push(value_73);
            value_71();
          }
        };
        if (value_68 == "OnDataToUI") director.onDataToUI(arg3_6, callback_15); else director.onDataToUIRaw(arg3_6, callback_15);
        var callback_16 = function () {
          console.log("tear down route listeners for " + value_70);
          if (callback_15) {
            if (value_68 == "OnDataToUI") {
              director.removeOnDataToUIListener(arg3_6, callback_15);
            } else {
              director.removeOnDataToUIRawListener(arg3_6, callback_15);
            }
          }
        };
        return callback_16;
      },
      initCallback: function (arg1_47) {
        arg1_47({
          status: "started"
        });
      }
    });
  };
  router.get("/api/v1/items/variables", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_16, res_15) {
    exports.itemVariablesReq(req_16, res_15, undefined, undefined);
  });
  router.get("/api/v1/items/variables/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/api/v1/items/datatoui", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_17, res_16) {
    exports.subscribeDataToUI(req_17, res_16);
  });
  router.get("/api/v1/items/datatoui/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.post("/api/v1/items/tileaggregate", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_18, res_17) {
    exports.tileAggregateReq(req_18, res_17);
  });
  router.get("/api/v1/items/tileaggregate/html", rh.requireAuth("/director-readonly"), function (req_19, res_18) {
    res_18.locals.query = req_19.query;
    res_18.render("variablegroups", {
      open: "<*",
      close: "*>"
    });
  });
  router.get("/api/v1/items/:id([0-9]+)/code_items", rh.requireAuth("/director-readonly"), director.checkDeviceId, function (req_20, res_19) {
    director.getAllCodeItems(function (arg1_48, arg2_13) {
      if (arg1_48) res_19.status(400).send({
        error: arg1_48
      }); else {
        var items_9 = [];
        for (var value_74 = 0; value_74 < arg2_13.length; value_74++) {
          var value_75 = arg2_13[value_74];
          if (value_75.deviceid == req_20.params.id) items_9.push(value_75);
        }
        res_19.send(items_9);
      }
    });
  });
  router.get("/api/v1/items/:id([0-9]+)/network", rh.requireAuth("/director-readonly"), rh.parseQ, director.checkDeviceId, function (req_21, res_20) {
    value_5(req_21, res_20, req_21.locals.q, req_21.locals.deviceId);
  });
  router.get("/api/v1/items/:id([0-9]+)/network/html", rh.requireAuth("/director-readonly"), director.checkDeviceId, rh.genericSubscription);
  router.get("/api/v1/items/:id([0-9]+)/bindings", rh.requireAuth("/director-readonly"), director.checkDeviceId, rh.parseQ, bindingManager.itemAvBindingReq);
  router.get("/api/v1/items/:id([0-9]+)/bindings/html", rh.requireAuth("/director-readonly"), director.checkDeviceId, rh.genericSubscription);
  router.delete("/api/v1/items/:id([0-9]+)/bindings/:bindingId", rh.requireAuth("/director"), director.checkDeviceId, function (req_22, res_21) {
    var value_76;
    value_76 = req_22.locals.deviceId;
    var number_5 = Number(req_22.params.bindingId);
    if (isNaN(number_5)) {
      res_21.status(400).send({
        error: "bindingInvalid id specified."
      });
      return;
    }
    var bindingClass_2 = req_22.body.bindingClass;
    bindingManager.Connections_RemoveBinding(value_76, number_5, bindingClass_2, function (arg1_49, arg2_14) {
      if (arg1_49) res_21.status(400).send(arg1_49); else res_21.send(arg2_14);
    });
  });
  router.post("/api/v1/items/:sourceItemId/bindings/:sourceBindingId", rh.requireAuth("/director"), function (req_23, res_22) {
    var number_6 = Number(req_23.params.sourceItemId);
    var number_7 = Number(req_23.params.sourceBindingId);
    var number_8 = Number(req_23.body.destinationItemId);
    var number_9 = Number(req_23.body.destinationBindingId);
    var bindingClass_3 = req_23.body.bindingClass;
    var value_77;
    var value_78;
    bindingManager.Connections_GetBindingsByDevice(number_6, function (arg1_50, arg2_15) {
      if (arg1_50) {
        res_22.status(400).send(arg1_50);
        return;
      }
      if (arg2_15.length == 0) {
        res_22.status(400).send({
          error: "The specified item (" + number_7 + ") has no connections."
        });
        return;
      }
      var value_79 = false;
      for (var value_80 = 0; value_80 < arg2_15.length; value_80++) {
        var value_81 = arg2_15[value_80];
        if (value_81.bindingId == number_7 && value_81.bindingClass == bindingClass_3) {
          value_79 = true;
          value_77 = value_81;
          bindingManager.Connections_GetBindingsByDevice(number_8, function (arg1_51, arg2_16) {
            if (arg1_51) {
              res_22.status(400).send(arg1_51);
              return;
            }
            if (arg2_16.length == 0) {
              res_22.status(400).send({
                error: "The specified destinationItemId (" + number_8 + ") has no connections."
              });
              return;
            }
            var value_82 = false;
            for (var value_83 = 0; value_83 < arg2_16.length; value_83++) {
              var value_84 = arg2_16[value_83];
              if (value_84.bindingId == number_9 && value_84.bindingClass == bindingClass_3) {
                value_82 = true;
                value_78 = value_84;
                if (value_77.bindingClass != value_78.bindingClass) {
                  res_22.status(400).send({
                    error: "The specified destinationBindingId is not of the same class as the bindingId."
                  });
                  return;
                }
                if (value_77 == "Input" && value_77.inputoutput == value_78.inputoutput) {
                  res_22.status(400).send({
                    error: "The specified bindingId is an input. The destinationBindingId must be an output."
                  });
                  return;
                }
                if (value_77 == "Output" && value_77.inputoutput == value_78.inputoutput) {
                  res_22.status(400).send({
                    error: "The specified bindingId is an output. The destinationBindingId must be an input."
                  });
                  return;
                }
                var value_85;
                var value_86;
                if (value_77.inputoutput == "Output") {
                  value_85 = value_78;
                  value_86 = value_77;
                } else if (value_77.inputoutput == "Input") {
                  value_85 = value_77;
                  value_86 = value_78;
                } else {
                  throw new Error("inputoutput sourcebinding set to an unknown value");
                }
                bindingManager.Connections_AddBinding(value_86.id, value_86.bindingId, value_85.id, value_85.bindingId, bindingClass_3, function (arg1_52, arg2_17) {
                  if (arg1_52) {
                    res_22.status(400).send({
                      error: arg1_52.message
                    });
                  } else {
                    var value_87 = rh.onWithTimeout(director, "OnBindingAdded", function (arg1_53) {
                      if (arg1_53.iddeviceconsumer == value_85.id && arg1_53.idbindingconsumer == value_85.bindingId && arg1_53.idbindingprovider == value_86.bindingId && arg1_53.iddeviceprovider == value_86.id) {
                        value_87({
                          clear: true,
                          removeListener: true
                        });
                        res_22.send({
                          status: "success"
                        });
                      }
                    }, function (arg1_54) {
                      res_22.status(400).send({
                        error: arg1_54.message
                      });
                    }, 10000);
                  }
                });
              }
            }
            if (!value_82) {
              res_22.status(400).send({
                error: "The specified destination bindingId (" + number_9 + ") does not exist on this item."
              });
              return;
            }
          });
        }
      }
      if (!value_79) {
        res_22.status(400).send({
          error: "The specified source bindingId (" + number_7 + ") does not exist on this item."
        });
        return;
      }
    });
  });
  exports.sendItemCommand = function (arg1_55, res_23) {
    var items_10 = [];
    Promise.try(function () {
      return ph.getCommandCache().then(function (arg1_56) {
        var aCommands_2 = arg1_55.locals.aCommands;
        var deviceId_2 = arg1_55.locals.deviceId;
        var value_88 = director.ItemTableIndexedByDevice[deviceId_2];
        var value_89 = director.ItemTableIndexedByDevice[value_88.protocolId];
        var commandCacheFilename = ph.getCommandCacheFilename(value_88);
        res_23.routeMetaData = {
          type: "command",
          command: aCommands_2,
          name: commandCacheFilename
        };
        if (aCommands_2[0] === null) res_23.routeMetaData.command = arg1_55.locals.command;
        return Promise.each(aCommands_2, function (req_24) {
          var command_2 = arg1_55.locals.command;
          var tParams_2 = arg1_55.locals.tParams;
          var isAsync_2 = arg1_55.locals.isAsync;
          var checkOnline_2 = arg1_55.locals.checkOnline;
          var coerceexcepttags_2 = arg1_55.locals.coerceexcepttags;
          var coerce_2 = arg1_55.locals.coerce;
          if (req_24) {
            command_2 = req_24.command;
            tParams_2 = req_24.tParams || req_24.params;
            isAsync_2 = req_24.async;
            coerce_2 = req_24.coerce;
            if (typeof coerce_2 == "undefined") coerce_2 = true;
            coerceexcepttags_2 = req_24.coerceexcepttags;
            if (typeof isAsync_2 == "undefined") isAsync_2 = false;
          }
          if (!command_2) {
            return Promise.reject(new Error("Command missing."));
          }
          var value_90 = arg1_56.jsItems[commandCacheFilename];
          if (value_90 && value_90.buildCommandConditional) {
            var value_91 = {
              command: command_2,
              params: tParams_2
            };
            value_90.buildCommandConditional(value_91);
            command_2 = value_91.command;
            tParams_2 = value_91.params;
            if (Array.isArray(tParams_2)) {
              var value_92 = {};
              for (var value_93 = 0; value_93 < tParams_2.length; value_93++) {
                var value_94 = tParams_2[value_93];
                var value_95 = value_94.value;
                if (value_94.type) {
                  value_95 = {
                    value: value_94.value,
                    type: value_94.type
                  };
                }
                value_92[value_94.name] = value_95;
              }
              tParams_2 = value_92;
            }
          }
          if (checkOnline_2 && value_89 && value_89.hasOwnProperty("isOnline") && value_89.isOnline == false) {
            logger.info("Device id ", deviceId_2, " is offline. Not sending command.");
            res_23.status(400).send({
              error: "offline"
            });
            return;
          }
          if (isAsync_2) {
            return director.sendAsyncDeviceCommandPromise(deviceId_2, command_2, tParams_2).then(function (arg1_57) {
              var value_96 = {};
              if (arg1_57 != null) value_96 = rh.parser.toJson(arg1_57, {
                sanitize: false,
                object: true,
                coerce: coerce_2,
                coerceexcepttags: coerceexcepttags_2
              }).c4soap;
              items_10.push(value_96);
            });
          } else {
            return director.sendDeviceCommandPromise(deviceId_2, command_2, tParams_2).then(function (arg1_58) {
              var value_97 = {};
              if (arg1_58 != null) value_97 = rh.parser.toJson(arg1_58, {
                sanitize: false,
                object: true,
                coerce: coerce_2,
                coerceexcepttags: coerceexcepttags_2
              }).c4soap;
              items_10.push(value_97);
            });
          }
        });
      });
    }).then(function (arg1_59) {
      if (items_10 && items_10.length == 1) res_23.send(items_10[0]); else res_23.send(items_10);
    }).catch(function (error_3) {
      res_23.status(400).send({
        error: error_3.message
      });
    });
  };
  exports.getCommandParameters = function (req_25, arg2_18, arg3_7) {
    var value_98;
    if (req_25.locals && req_25.locals.deviceId) value_98 = req_25.locals.deviceId;
    if (!value_98) value_98 = Number(req_25.params.id);
    if (isNaN(value_98)) {
      arg2_18.status(404).send({
        error: "Invalid id specified."
      });
      return;
    }
    var value_99 = req_25.body.aCommands || [null];
    var command_3 = req_25.body.command;
    if (!command_3 && value_99[0] == null) {
      if (req_25.params && req_25.params.command) {
        command_3 = req_25.params.command;
      } else {
        arg2_18.status(400).send({
          error: "No command specified"
        });
        return;
      }
    }
    var value_100 = rh.stringToBoolean(req_25.body.coerce);
    if (typeof req_25.body.coerce == "undefined" && !coerceexcepttags_3) value_100 = true;
    var coerceexcepttags_3 = req_25.body.coerceexcepttags;
    if (coerceexcepttags_3) {
      coerceexcepttags_3 = coerceexcepttags_3.split(/,/);
    }
    var value_101 = false;
    if (typeof req_25.body.checkOnline != "undefined") value_101 = rh.stringToBoolean(req_25.body.checkOnline);
    if (typeof req_25.query.CHECKONLINE != "undefined") value_101 = rh.stringToBoolean(req_25.query.CHECKONLINE);
    var tParams_3 = req_25.body.tParams;
    if (!tParams_3) tParams_3 = req_25.body.params;
    if (!tParams_3) tParams_3 = {};
    var value_102 = true;
    if (typeof req_25.body.async != "undefined") value_102 = rh.stringToBoolean(req_25.body.async);
    if (typeof req_25.query.ASYNC != "undefined") value_102 = rh.stringToBoolean(req_25.query.ASYNC);
    if (!req_25.locals) req_25.locals = {};
    if (command_3) {
      req_25.locals.tParams = tParams_3;
      req_25.locals.isAsync = value_102;
      req_25.locals.command = command_3;
      req_25.locals.coerceexcepttags = coerceexcepttags_3;
      req_25.locals.coerce = value_100;
    }
    if (value_99) {
      req_25.locals.aCommands = value_99;
    }
    req_25.locals.deviceId = value_98;
    req_25.locals.checkOnline = value_101;
    arg3_7();
  };
  router.put("/api/v1/items/:id([0-9]+)/commands", rh.requireAuth("/director-readonly"), director.checkDeviceId, exports.getCommandParameters, function (req_26, res_24) {
    exports.sendItemCommand(req_26, res_24);
  });
  router.post("/api/v1/items/:id([0-9]+)/commands", rh.requireAuth("/director-readonly"), director.checkDeviceId, exports.getCommandParameters, function (req_27, res_25) {
    exports.sendItemCommand(req_27, res_25);
  });
  router.put("/api/v1/items/commands", rh.requireAuth("/director-readonly"), rh.parseQ, function (req_28, res_26) {
    var command_4 = req_28.body.command;
    if (!command_4) {
      res_26.status(400).send({
        error: "No command specified"
      });
      return;
    }
    var value_103 = rh.stringToBoolean(req_28.body.coerce);
    if (typeof req_28.body.coerce == "undefined" && !coerceexcepttags_4) value_103 = true;
    var coerceexcepttags_4 = req_28.body.coerceexcepttags;
    if (coerceexcepttags_4) {
      coerceexcepttags_4 = coerceexcepttags_4.split(/,/);
    }
    if (req_28.body.deviceids && typeof req_28.body.deviceids != "string") req_28.body.deviceids = req_28.body.deviceids.toString();
    var value_104 = req_28.body.deviceids.split(/,/);
    var items_11 = [];
    _.each(value_104, function (arg1_60) {
      items_11.push(Number(arg1_60));
    });
    if (items_11.length == 0) {
      res_26.status(400).send({
        error: "No comma separated deviceids list specified"
      });
      return;
    }
    var tParams_4 = req_28.body.tParams;
    if (!tParams_4) tParams_4 = {};
    var value_105 = rh.stringToBoolean(req_28.body.async);
    var SUBSCRIPTIONCLIENT_5 = req_28.query.SUBSCRIPTIONCLIENT;
    if (!SUBSCRIPTIONCLIENT_5) {
      SUBSCRIPTIONCLIENT_5 = req_28.body.SubscriptionClient;
      req_28.query.SUBSCRIPTIONCLIENT = SUBSCRIPTIONCLIENT_5;
    }
    if (SUBSCRIPTIONCLIENT_5 && value_105) {
      exports.subscribeDataToUI(req_28, res_26, items_11);
    }
    var items_12 = [];
    Promise.each(items_11, function (arg1_61) {
      if (value_105) {
        return director.sendAsyncDeviceCommandPromise(arg1_61, command_4, tParams_4).then(function (arg1_62) {
          var value_106 = {};
          if (arg1_62 != null) value_106 = rh.parser.toJson(arg1_62, {
            sanitize: false,
            object: true,
            coerce: value_103,
            coerceexcepttags: coerceexcepttags_4
          }).c4soap;
          var value_107 = {};
          value_107[arg1_61] = value_106;
          items_12.push(value_107);
        });
      } else {
        return director.sendDeviceCommandPromise(arg1_61, command_4, tParams_4).then(function (arg1_63) {
          var value_108 = {};
          if (arg1_63 != null) value_108 = rh.parser.toJson(arg1_63, {
            sanitize: false,
            object: true,
            coerce: value_103,
            coerceexcepttags: coerceexcepttags_4
          }).c4soap;
          var value_109 = {};
          value_109[arg1_61] = value_108;
          items_12.push(value_109);
        });
      }
    }).then(function () {
      if (value_105 == false) {
        res_26.send(items_12);
      }
    }).catch(function (error_4) {
      res_26.status(400).send({
        error: error_4
      });
    });
  });
  router.get("/api/v1/items/commands/html", rh.requireAuth("/director-readonly"), function (req_29, res_27) {
    res_27.locals.query = req_29.query;
    res_27.render("multiplex_commands", {
      open: "<*",
      close: "*>"
    });
  });
  router.post("/api/v1/items/events/cache_status", rh.requireAuth("/director-readonly"), ph.controlCacheReq);
  router.get("/api/v1/items/events", rh.requireAuth("/director-readonly"), rh.parseQ, function (req_30, res_28) {
    var qFromString = rh.getQFromString(req_30.query.ITEMQ);
    ph.getEventsReq(req_30, res_28, qFromString);
  });
  router.get("/api/v1/items/events/html", rh.requireAuth("/director-readonly"), rh.parseQ, rh.genericSubscription);
  router.get("/api/v1/items/commands", rh.requireAuth("/director-readonly"), rh.parseQ, function (req_31, res_29) {
    var qFromString_2 = rh.getQFromString(req_31.query.ITEMQ);
    ph.getItemCommandsReq(req_31, res_29, qFromString_2);
  });
  router.get("/api/v1/items/conditionals", rh.requireAuth("/director-readonly"), rh.parseQ, function (req_32, res_30) {
    var qFromString_3 = rh.getQFromString(req_32.query.ITEMQ);
    ph.getConditionalsReq(req_32, res_30, qFromString_3);
  });
  router.get("/api/v1/items/loops", rh.requireAuth("/director-readonly"), rh.parseQ, function (req_33, res_31) {
    var qFromString_4 = rh.getQFromString(req_33.query.ITEMQ);
    ph.getLoopsReq(req_33, res_31, qFromString_4);
  });
  exports.addEventManagerAgentRoutes = function (arg1_64, arg2_19, arg3_8) {
    arg1_64.get(arg3_8 + "/commands", rh.requireAuth("/director-readonly"), rh.parseQ, arg2_19, ph.getItemCommandsReq);
    arg1_64.post(arg3_8 + "/commands", rh.requireAuth("/director-readonly"), arg2_19, exports.getCommandParameters, exports.sendItemCommand);
    arg1_64.get(arg3_8 + "/conditionals", rh.requireAuth("/director-readonly"), rh.parseQ, arg2_19, ph.getConditionalsReq);
    arg1_64.get(arg3_8 + "/loops", rh.requireAuth("/director-readonly"), rh.parseQ, arg2_19, ph.getLoopsReq);
    arg1_64.post(arg3_8 + "/commands", rh.requireAuth("/director-readonly"), arg2_19, exports.getCommandParameters, exports.sendItemCommand);
    arg1_64.post(arg3_8 + "/:eventId/commands", rh.requireAuth("/director-readonly"), arg2_19, ph.postCommand);
    arg1_64.post(arg3_8 + "/:eventId/conditionals", rh.requireAuth("/director-readonly"), arg2_19, ph.postConditional);
    arg1_64.post(arg3_8 + "/:eventId/loops", rh.requireAuth("/director-readonly"), arg2_19, ph.postLoop);
    arg1_64.post(arg3_8 + "/:eventId/delay", rh.requireAuth("/director-readonly"), arg2_19, ph.addControl("DELAY"));
    arg1_64.post(arg3_8 + "/:eventId/break", rh.requireAuth("/director-readonly"), arg2_19, ph.addControl("BREAK"));
    arg1_64.post(arg3_8 + "/:eventId/stop", rh.requireAuth("/director-readonly"), arg2_19, ph.addControl("RETURN"));
    arg1_64.delete(arg3_8 + "/:eventId/:codeItemId", rh.requireAuth("/director-readonly"), arg2_19, ph.deleteCodeItem);
    arg1_64.post(arg3_8 + "/:eventId/:codeItemId", rh.requireAuth("/director-readonly"), arg2_19, ph.alterCodeItem);
    arg1_64.put(arg3_8 + "/:eventId", rh.requireAuth("/director-readonly"), arg2_19, ph.triggerEvent);
  };
  exports.addEventManagerRoutes = function (arg1_65, arg2_20, arg3_9) {
    arg1_65.get(arg3_9 + "/custom_select_data", rh.requireAuth("/director-readonly"), arg2_20, ph.customSelectDataReq);
    arg1_65.get(arg3_9 + "/events", rh.requireAuth("/director-readonly"), rh.parseQ, arg2_20, ph.getEventsReq);
    arg1_65.get(arg3_9 + "/events/html", rh.requireAuth("/director-readonly"), rh.parseQ, arg2_20, ph.getEventsReq, rh.genericSubscription);
    arg1_65.get(arg3_9 + "/events/:eventId", rh.requireAuth("/director-readonly"), arg2_20, ph.getEventsReq);
    arg1_65.get(arg3_9 + "/commands", rh.requireAuth("/director-readonly"), rh.parseQ, arg2_20, ph.getItemCommandsReq);
    arg1_65.post(arg3_9 + "/commands", rh.requireAuth("/director-readonly"), arg2_20, exports.getCommandParameters, exports.sendItemCommand);
    arg1_65.get(arg3_9 + "/conditionals", rh.requireAuth("/director-readonly"), rh.parseQ, arg2_20, ph.getConditionalsReq);
    arg1_65.get(arg3_9 + "/loops", rh.requireAuth("/director-readonly"), rh.parseQ, arg2_20, ph.getLoopsReq);
    arg1_65.post(arg3_9 + "/events/:eventId/commands", rh.requireAuth("/director-readonly"), arg2_20, ph.postCommand);
    arg1_65.post(arg3_9 + "/events/:eventId/conditionals", rh.requireAuth("/director-readonly"), arg2_20, ph.postConditional);
    arg1_65.post(arg3_9 + "/events/:eventId/loops", rh.requireAuth("/director-readonly"), arg2_20, ph.postLoop);
    arg1_65.post(arg3_9 + "/events/:eventId/delay", rh.requireAuth("/director-readonly"), arg2_20, ph.addControl("DELAY"));
    arg1_65.post(arg3_9 + "/events/:eventId/break", rh.requireAuth("/director-readonly"), arg2_20, ph.addControl("BREAK"));
    arg1_65.post(arg3_9 + "/events/:eventId/stop", rh.requireAuth("/director-readonly"), arg2_20, ph.addControl("RETURN"));
    arg1_65.delete(arg3_9 + "/events/:eventId/:codeItemId", rh.requireAuth("/director-readonly"), arg2_20, ph.deleteCodeItem);
    arg1_65.post(arg3_9 + "/events/:eventId/:codeItemId", rh.requireAuth("/director-readonly"), arg2_20, ph.alterCodeItem);
    arg1_65.put(arg3_9 + "/events/:eventId", rh.requireAuth("/director-readonly"), arg2_20, ph.triggerEvent);
  };
  exports.addEventManagerRoutes(router, director.checkDeviceId, "/api/v1/items/:id([0-9]+)");
  router.get("/api/v1/items/:id([0-9]+)/c4z/(.*)", rh.requireAuth("/director-readonly"), director.checkDeviceId, function (req_34, res_32) {
    var deviceId_3 = req_34.locals.deviceId;
    var projItem_2 = req_34.locals.projItem;
    var value_110 = Path.parse(projItem_2.filename);
    if (value_110.ext.toLowerCase() != ".c4z") {
      res_32.status(400).send({
        error: "item not a c4z"
      });
      return;
    }
    var value_111 = Path.join(config.get("c4zLocation"), value_110.name, req_34.params[0]);
    if (!fs.existsSync(value_111)) {
      res_32.status(400).send({
        error: value_111 + " does not exist."
      });
      return;
    }
    var value_112 = fs.createReadStream(value_111);
    value_112.pipe(res_32);
  });
  exports.itemIconsReq = function (arg1_66, res_33, arg3_10, arg4_4) {
    var VariablesTable_2 = director.VariablesTable;
    var items_13 = [];
    var value_113 = arg1_66.locals.fl || [];
    function helper_21(arg1_67) {
      var value_114 = null;
      value_114 = director.ItemTableIndexedByDevice[arg1_67];
      if (!value_114) {
        return Promise.reject(new Error("item not found"));
      }
      if (!value_114.proxyMeta) {
        return Promise.resolve();
      }
      var value_115 = value_114.proxyMeta[0];
      if (value_115) {
        if (value_115.smallSource == "c4z") {
          var filename_2 = value_114.filename;
          if (value_114.protocolId != value_114.id) {
            filename_2 = value_114.protocolFilename;
          }
          var value_116 = Path.parse(filename_2);
          if (value_116.ext.toLowerCase() != ".c4z") {
            return Promise.reject(new Error("item not a c4z"));
          }
          var value_117 = Path.join(config.get("c4zLocation"), value_116.name, "www");
          var value_118;
          var value_119;
          return Promise.all([fs.readFileAsync(Path.join(value_117, value_115.smallImage.replace(/\\/g, "/")), {
            encoding: "base64"
          }).then(function (value_118Arg) {
            value_118 = value_118Arg;
          }), fs.readFileAsync(Path.join(value_117, value_115.largeImage.replace(/\\/g, "/")), {
            encoding: "base64"
          }).then(function (value_119Arg) {
            value_119 = value_119Arg;
          })]).then(function () {
            var value_121 = _.clone(value_115);
            value_121.smallImage = value_118;
            value_121.largeImage = value_119;
            value_121.id = value_114.id;
            value_121.name = value_114.name;
            return value_121;
          }).catch(function (error_5) {
            logger.error("Error reading icon file: " + error_5.message);
            var value_122 = _.clone(value_115);
            value_122.smallImage = "iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAARklEQVQ4T2NkwA0cGBgY9kOlHRkYGA5gU8o4agDDaBgwDPcwEGBgYDCAJvULDAwMH0jNCwoMDAzxUE0LGRgYHpBqAH1yIwCNYCARtPqExwAAAABJRU5ErkJggg==";
            value_122.largeImage = "iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAYAAABzenr0AAAAXUlEQVRYR+3XMQrAIAxG4efNvFn1Zh6tZKp0EOIiLe+HLBIxfGSxsJcGXK+rHYjzVEqq+2l2AAUUUEABBRRQQAEFFDguUIGoOQOISmX3X5B6ZNX82QGO74AD/EfgBkHoPCHY7jliAAAAAElFTkSuQmCC";
            value_122.id = value_114.id;
            value_122.name = value_114.name;
            return value_122;
          });
        } else {
          var value_120 = _.clone(value_115);
          value_120.id = value_114.id;
          value_120.name = value_114.name;
          return Promise.resolve(value_120);
        }
      } else {
        return Promise.resolve();
      }
    }
    var ItemTable_2 = director.ItemTable;
    if (typeof arg4_4 != "undefined") {
      ItemTable_2 = sift({
        id: Number(arg4_4)
      }, ItemTable_2);
    }
    var items_14 = _.map(ItemTable_2, "id");
    Promise.map(items_14, function (arg1_68) {
      return helper_21(arg1_68);
    }).then(function (arg1_69) {
      if (arg3_10) arg1_69 = sift(arg3_10, arg1_69);
      arg1_69 = _.compact(arg1_69);
      if (value_113 && Array.isArray(value_113) && value_113.length > 0) arg1_69 = rh.filterItems(arg1_69, value_113);
      res_33.send(arg1_69);
    }).catch(function (error_6) {
      res_33.status(400).send({
        error: error_6.message,
        stack: error_6.stack
      });
    });
  };
  router.get("/api/v1/items/:id([0-9]+)/icons", rh.requireAuth("/director-readonly"), director.checkDeviceId, rh.parseQ, function (req_35, res_34) {
    var deviceId_4 = req_35.locals.deviceId;
    exports.itemIconsReq(req_35, res_34, req_35.locals.q, deviceId_4);
  });
  router.get("/api/v1/items/icons", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_36, res_35) {
    exports.itemIconsReq(req_36, res_35, req_36.locals.q);
  });
  router.get("/api/v1/items/icons/html", rh.requireAuth("/director"), function (req_37, res_36) {
    res_36.locals.query = req_37.query;
    res_36.render("icons", {
      title: "icons",
      open: "<*",
      close: "*>"
    });
  });
  router.get("/api/v1/items/:id([0-9]+)/documentation", rh.requireAuth("/director-readonly"), director.checkDeviceId, function (req_38, res_37) {
    exports.getDocumentationReq(req_38, res_37);
  });
  exports.getDocumentationReq = function (arg1_70, res_38) {
    var projItem_3 = arg1_70.locals.projItem;
    var derefValue = rh.getDerefValue("config.documentation", projItem_3);
    if (derefValue) {
      var value_123 = {
        id: projItem_3.id,
        name: projItem_3.name
      };
      value_123.type = "text";
      if (derefValue.file) {
        var value_124 = Path.parse(derefValue.file);
        value_123.file = derefValue.file;
        value_123.type = value_124.ext.substring(1);
        value_123.filetype = value_124.ext.substring(1);
      } else {
        value_123.type = "text";
        value_123.documentation = derefValue;
      }
      res_38.send(value_123);
    } else {
      res_38.send({
        status: "No documentation found"
      });
    }
  };
  router.get("/api/v1/items/:id([0-9]+)/translations/:language", rh.requireAuth("/director-readonly"), director.checkDeviceId, function (req_39, res_39) {
    exports.getTranslationsReq(req_39, res_39);
  });
  exports.getTranslationsReq = function (req_40, res_40) {
    var projItem_4 = req_40.locals.projItem;
    var value_125 = false;
    var derefValue_2 = rh.getDerefValue("capabilities.navigator_display_option.translation_url", projItem_4);
    if (!derefValue_2) {
      derefValue_2 = "controller://driver/anydriver/translations/";
    }
    if (req_40.query.JSON) {
      value_125 = true;
    }
    if (!req_40.params.language) {
      res_40.status(400).send({
        error: "must specify a language"
      });
      return;
    }
    var value_126 = url.parse(derefValue_2);
    if (value_126.protocol == "controller:") {
      var value_127;
      if (value_126.hostname == "driver") {
        var value_128 = Path.parse(projItem_4.protocolFilename || projItem_4.filename);
        if (value_128.ext.toLowerCase() != ".c4z") {
          res_40.status(400).send({
            error: "item not a c4z"
          });
          return;
        }
        var value_129 = value_126.path.split("/");
        value_129.shift();
        value_129.shift();
        value_129 = value_129.join("/");
        value_127 = Path.join("/", "mnt", "internal", "c4z", value_128.name, "www", value_129, req_40.params.language + ".po");
      } else {
        value_127 = value_126.path;
      }
      if (!fs.existsSync(value_127)) {
        res_40.status(404).send({
          error: "translation does not exist."
        });
        return;
      }
      var value_130 = fs.createReadStream(value_127);
      if (!value_125) return value_130.pipe(res_40); else {
        var items_15 = [];
        value_130.on("data", function (arg1_71) {
          items_15.push(arg1_71);
        });
        value_130.on("close", function () {
          var value_132 = Buffer.concat(items_15).toString();
          var gettext_parser = require("gettext-parser");
          var value_133 = gettext_parser.po.parse(value_132);
          return res_40.send(value_133);
        });
      }
    } else {
      var value_131 = {
        url: derefValue_2
      };
      request.get(value_131).pipe(res_40);
      return;
    }
  };
  exports.getActionsReq = function (arg1_72, res_41) {
    var projItem_5 = arg1_72.locals.projItem;
    var value_134 = arg1_72.locals.fl || [];
    if (projItem_5 && projItem_5.config && projItem_5.config.actions) {
      var action_2 = projItem_5.config.actions.action;
      if (!Array.isArray(action_2)) action_2 = [action_2];
      var items_16 = [];
      _.each(action_2, function (req_41) {
        var value_136 = {
          name: req_41.name,
          command: req_41.command
        };
        if (req_41.params && req_41.params.param) {
          value_136.params = req_41.params.param;
        }
        items_16.push(value_136);
      });
      var value_135 = {
        id: projItem_5.id,
        name: projItem_5.name,
        actions: items_16
      };
      if (value_134 && Array.isArray(value_134) && value_134.length > 0) value_135 = rh.filterItem(value_135, value_134);
      res_41.send(value_135);
    } else {
      res_41.status(404).send({
        status: "No actions found"
      });
    }
  };
  router.get("/api/v1/items/:id([0-9]+)/actions", rh.requireAuth("/director-readonly"), director.checkDeviceId, exports.getActionsReq);
  exports.postActionsReq = function (req_42, res_42) {
    var action_3 = req_42.body.action;
    if (!action_3) action_3 = req_42.params.action;
    if (!action_3) {
      res_42.status(400).send({
        error: "Must supply action parameter"
      });
      return;
    }
    var body_2 = req_42.body;
    if (!body_2) body_2 = {}; else body_2.ACTION = action_3;
    delete body_2.action;
    director.sendAsyncDeviceCommand(req_42.locals.deviceId, "LUA_ACTION", body_2, function (arg1_73, arg2_21) {
      if (arg1_73) {
        res_42.status(500).send({
          error: arg1_73
        });
        return;
      }
      var value_137 = {};
      if (arg2_21 != null) value_137 = rh.parser.toJson(arg2_21, {
        sanitize: false,
        object: true
      }).c4soap;
      res_42.send(value_137);
    });
  };
  router.put("/api/v1/items/:id([0-9]+)/actions", rh.requireAuth("/director-readonly"), director.checkDeviceId, exports.postActionsReq);
  exports.postPropertiesReq = function (arg1_74, res_43) {
    var deviceId_5 = arg1_74.locals.deviceId;
    var properties_2 = arg1_74.body.properties;
    var async_2 = arg1_74.body.async;
    if (typeof properties_2 == "undefined") {
      properties_2 = arg1_74.body;
      if (typeof properties_2 == "object" && Object.keys(properties_2).length == 0) {
        res_43.status(400).send({
          error: "No properties specified in POST body."
        });
        return;
      }
    }
    Promise.map(Object.keys(properties_2), function (arg1_75) {
      let value_138 = properties_2[arg1_75];
      if (typeof value_138 == "string") {
        value_138 = {
          value: value_138,
          type: "STRING"
        };
      }
      if (async_2) {
        return director.sendAsyncDeviceCommandPromise(deviceId_5, "UPDATE_PROPERTY", {
          Name: arg1_75,
          Value: value_138
        });
      } else {
        return director.sendDeviceCommandPromise(deviceId_5, "UPDATE_PROPERTY", {
          Name: arg1_75,
          Value: value_138
        });
      }
    }).then(function () {
      res_43.send({
        result: "updated"
      });
    }).catch(function (error_7) {
      res_43.status(400).send({
        error: error_7.message
      });
    });
  };
  router.post("/api/v1/items/:id([0-9]+)/properties", rh.requireAuth("/director-readonly"), director.checkDeviceId, exports.postPropertiesReq);
  function helper_3(arg1_76, arg2_22) {
    return exports.getDeviceProperties(arg1_76, null, arg2_22).then(function (arg1_77) {
      let items_17 = [];
      for (let value_139 of arg1_77) {
        let value_140 = {
          id: value_139.id,
          devicecommand: {
            command: "UPDATE_PROPERTY",
            id: value_139.id,
            name: value_139.name,
            value: value_139.value,
            attribs: value_139.attribs
          }
        };
        items_17.push(value_140);
        if (value_139.hasOwnProperty("list")) {
          let value_141 = {
            id: value_139.id,
            devicecommand: {
              command: "UPDATE_PROPERTY_LIST",
              id: value_139.id,
              name: value_139.name,
              value: value_139.list
            }
          };
          items_17.unshift(value_141);
        }
      }
      return items_17;
    }).catch(function (error_8) {
      logger.error("initialProps:", error_8);
    });
  }
  exports.getDeviceProperties = function (arg1_78, arg2_23, arg3_11) {
    var items_18 = [];
    var value_142 = director.ItemTableIndexedByDevice[arg1_78];
    var value_143 = false;
    if (value_142.control == "lua_gen") {
      value_143 = true;
    }
    if (value_143) {
      function helper_22(idArg) {
        return director.sendDeviceCommandPromise(idArg, "GET_PROPERTIES_SYNC", {}).then(function (arg1_79) {
          var value_144;
          if (arg3_11 != false) {
            value_144 = rh.parser.toJson(arg1_79, {
              sanitize: false,
              object: true,
              coerce: true
            }).c4soap;
          } else {
            value_144 = rh.parser.toJson(arg1_79, {
              sanitize: false,
              object: true,
              coerce: false
            }).c4soap;
          }
          if (!value_144 || !value_144.properties) return;
          value_144 = value_144.properties.property;
          if (!Array.isArray(value_144)) value_144 = [value_144];
          for (let value_146 of value_144) {
            var value_145 = helper_4(value_146, idArg);
            value_145.id = idArg;
            if (!arg2_23 || arg2_23.indexOf(value_145.name) != -1) {
              items_18.push(value_145);
              delete value_145.command;
            }
          }
          return items_18;
        });
      }
      return helper_22(arg1_78);
    } else return new Promise(function (resolve_2, reject_2) {
      var value_147;
      if (arg3_11 != false) {
        value_147 = director.onDataToUIWithTimeout(arg1_78, function (arg1_80) {
          if (arg1_80.iddevice != arg1_78) return;
          if (arg1_80.data.devicecommand && arg1_80.data.devicecommand.command && arg1_80.data.devicecommand.command == "UPDATE_PROPERTY") {
            var value_148 = helper_4(arg1_80.data.devicecommand, arg1_80.iddevice);
            if (arg2_23.indexOf(value_148.name) != -1) {
              items_18.push(value_148);
              delete value_148.command;
            }
            if (items_18.length == arg2_23.length) {
              value_147({
                clear: true,
                removeListener: true
              });
              resolve_2(items_18);
            }
          }
        }, function (arg1_81) {
          reject_2(new Error(arg1_81));
        }, 10000);
      } else {
        value_147 = director.onDataToUIRawWithTimeout(arg1_78, function (arg1_82) {
          var value_149 = director.parseEventToJSON(arg1_82.xml, false);
          if (value_149.iddevice != arg1_78) return;
          if (value_149.data.devicecommand && value_149.data.devicecommand.command && value_149.data.devicecommand.command == "UPDATE_PROPERTY") {
            var value_150 = helper_4(value_149.data.devicecommand, value_149.iddevice);
            if (arg2_23.indexOf(value_150.name) != -1) {
              items_18.push(value_150);
              delete value_150.command;
            }
            if (items_18.length == arg2_23.length) {
              value_147({
                clear: true,
                removeListener: true
              });
              resolve_2(items_18);
            }
          }
        }, function (arg1_83) {
          reject_2(arg1_83);
        }, 10000);
      }
      director.sendDeviceCommandPromise(arg1_78, "GET_PROPERTIES", {});
    });
  };
  function helper_4(req_43, idArg_2) {
    var value_151 = {};
    if (req_43.params && req_43.params.param) {
      if (req_43.command) value_151.command = req_43.command;
      _.each(req_43.params.param, function (arg1_84) {
        if (arg1_84.name == "Name") value_151.name = arg1_84.value.static;
        if (arg1_84.name == "Value" && typeof arg1_84.value.static != "object") value_151.value = arg1_84.value.static;
        if (arg1_84.name == "Current" && typeof arg1_84.value.static != "object") value_151.current = arg1_84.value.static;
        if (arg1_84.name == "Attribs" && typeof arg1_84.value.static != "undefined") value_151.attribs = arg1_84.value.static;
        value_151.id = idArg_2;
      });
    }
    if (Object.keys(value_151).length > 0) return value_151; else return req_43;
  }
  function helper_5(arg1_85, arg2_24) {
    var value_152 = {};
    return helper_6(arg1_85, arg2_24).then(function (arg1_86) {
      for (var value_153 = 0; value_153 < arg1_86.length; value_153++) {
        var value_154 = arg1_86[value_153];
        value_152[value_154.name] = value_154;
      }
      return Promise.resolve(value_152);
    });
  }
  function helper_6(idArg_3, arg2_25) {
    function helper_23(arg1_87) {
      var c4soap_2 = rh.parser.toJson(arg1_87, {
        sanitize: false,
        object: true,
        coerce: arg2_25,
        excludeTags: rh.ItemExcludeTags
      }).c4soap;
      var items_19 = [];
      if (typeof c4soap_2.item == "undefined") return Promise.resolve(items_19);
      var config_2 = c4soap_2.item.devicedata.config;
      if (config_2 && config_2.properties && config_2.properties.property) {
        if (!Array.isArray(config_2.properties.property)) {
          config_2.properties.property = [config_2.properties.property];
        }
        items_19 = config_2.properties.property;
        for (var value_155 = 0; value_155 < items_19.length; value_155++) {
          items_19[value_155].id = idArg_3;
        }
      }
      return Promise.resolve(items_19);
    }
    return director.sendCommandPromise("GetItem", {
      iditem: idArg_3,
      filter: 0
    }, false).then(helper_23);
  }
  function helper_7(arg1_88, arg2_26, arg3_12) {
    return helper_5(arg1_88, arg3_12).then(function (arg1_89) {
      if (arg2_26.length == 0) {
        arg2_26 = Object.keys(arg1_89);
      }
      if (arg2_26.length == 0) {
        return Promise.resolve([]);
      }
      return exports.getDeviceProperties(arg1_88, arg2_26, arg3_12).then(function (arg1_90) {
        for (var value_156 = 0; value_156 < arg1_90.length; value_156++) {
          var value_157 = arg1_90[value_156];
          arg1_89[value_157.name].value = value_157.value;
          arg1_89[value_157.name].attribs = value_157.attribs;
        }
        var value_158 = _.toArray(arg1_89);
        if (value_158 && value_158.length == 0) value_158 = arg1_90;
        return Promise.resolve(value_158);
      });
    });
  }
  exports.getPropertiesReq = function (req_44, res_44) {
    var q_2 = req_44.locals.q;
    var fl_6 = req_44.locals.fl;
    var value_159 = true;
    if (req_44.query.hasOwnProperty("PARSEXML")) {
      value_159 = rh.stringToBoolean(req_44.query.PARSEXML);
    }
    var value_160 = true;
    if (req_44.query.hasOwnProperty("COERCE")) {
      value_160 = rh.stringToBoolean(req_44.query.COERCE);
    }
    var items_20 = [];
    if (req_44.query.hasOwnProperty("PROPERTIES")) {
      items_20 = req_44.query.PROPERTIES.split(/,/);
      if (items_20.length > 0 && items_20[0] != "") q_2 = rh.combineQand(q_2, {
        name: {
          $in: items_20
        }
      });
    }
    var value_161 = true;
    if (req_44.query.hasOwnProperty("INITIALPROPERTIES")) {
      value_161 = rh.stringToBoolean(req_44.query.INITIALPROPERTIES);
    }
    var projItem_6 = req_44.locals.projItem;
    var value_162 = director.ItemTableIndexedByDevice[projItem_6.protocolId];
    var value_163 = {};
    if (projItem_6.control == "lua_gen") {
      value_163[projItem_6.id] = true;
    }
    var value_164 = null;
    var SUBSCRIPTIONCLIENT_6 = req_44.query.SUBSCRIPTIONCLIENT;
    if (SUBSCRIPTIONCLIENT_6) {
      value_164 = ev.addSubscription({
        route: req_44.baseUrl + req_44.path,
        url: req_44.originalUrl
      });
      var subscriptionId_3 = value_164.initSubscription(req_44);
      var value_165 = "OnDataToUIRaw";
      value_164.addEvent({
        kind: value_165,
        id: Number(projItem_6.id)
      });
      if (projItem_6.protocolId != projItem_6.id) value_164.addEvent({
        kind: value_165,
        id: Number(projItem_6.protocolId)
      });
      value_164.on(value_165, function (arg1_91) {
        if (value_163[arg1_91.iddevice] && arg1_91.xml.indexOf("UPDATE_PROPERTY") == -1) {
          return;
        }
        arg1_91 = director.parseEventToJSON(arg1_91.xml, value_160);
        _.each(arg1_91.data, function (arg1_92, arg2_27) {
          if (fl_6.length == 0 || fl_6[0] == "all" || _.includes(fl_6, arg2_27.toLowerCase())) {
            var value_166 = helper_4(arg1_92, arg1_91.iddevice);
            if (!value_166) value_166 = null;
            var value_167 = {};
            value_167.id = arg1_91.iddevice;
            value_167[arg2_27] = value_166;
            if (value_159) {
              value_167 = rh.parseXMLinJSON(JSON.parse(JSON.stringify(value_167)));
            }
            value_164.emitToClient(value_167);
          }
        });
      });
      value_164.on("end", function () {});
      value_164.on("start", function () {
        if (value_161) {
          if (value_163[projItem_6.id]) {
            helper_3(projItem_6.id, value_160).then(function (arg1_93) {
              value_164.emitToClient(arg1_93);
            }).catch(function (error_9) {
              logger.error("initialProps:", error_9);
            });
          } else {
            director.sendDeviceCommand(projItem_6.id, "GET_PROPERTIES", [], function (arg1_94, arg2_28) {
              let value_168 = rh.parser.toJson(arg2_28, {
                sanitize: false,
                object: true,
                coerce: value_160
              });
              let State_2 = value_168.c4soap.State;
              if (!State_2) State_2 = value_168.c4soap.state;
              if (State_2) {
                if (!Array.isArray(State_2)) State_2 = [State_2];
                value_164.emitToClient(State_2);
              }
            });
          }
        }
      });
      value_164.init(SUBSCRIPTIONCLIENT_6);
      res_44.send({
        subscriptionId: subscriptionId_3
      });
    } else {
      var items_21 = [];
      helper_7(projItem_6.id, items_20, value_160).then(function (items_21Arg) {
        items_21 = items_21Arg;
        if (q_2) items_21 = rh.loadQ(q_2, items_21);
        if (fl_6 && Array.isArray(fl_6) && fl_6.length > 0) items_21 = rh.filterItems(items_21, fl_6);
        res_44.send(items_21);
      }).catch(function (error_10) {
        res_44.status(400).send({
          error: error_10.message
        });
      });
    }
  };
  router.get("/api/v2/items/:id([0-9]+)/properties", rh.requireAuth("/director-readonly"), rh.parseQ, director.checkDeviceId, exports.getPropertiesReq);
  router.get("/api/v2/items/:id([0-9]+)/properties/html", rh.requireAuth("/director-readonly"), director.checkDeviceId, function (req_45, res_45) {
    res_45.locals.query = req_45.query;
    var projItem_7 = req_45.locals.projItem;
    rh.genericSubscription(req_45, res_45);
  });
  exports.getDevicePropertiesV1 = function (arg1_95, arg2_29, arg3_13) {
    var items_22 = [];
    var protocolId_2 = director.ItemTableIndexedByDevice[arg1_95].protocolId;
    return new Promise(function (resolve_3, reject_3) {
      var value_169;
      if (arg3_13 != false) {
        value_169 = director.onDataToUIWithTimeout(arg1_95, function (arg1_96) {
          if (arg1_96.iddevice != arg1_95 && arg1_96.iddevice != protocolId_2) return;
          if (arg1_96.data.devicecommand && arg1_96.data.devicecommand.command && arg1_96.data.devicecommand.command == "UPDATE_PROPERTY") {
            var value_170 = helper_8(arg1_96.data.devicecommand, arg1_96.iddevice);
            if (arg2_29.indexOf(value_170.name) != -1) {
              items_22.push(value_170);
              delete value_170.command;
            }
            if (items_22.length == arg2_29.length) {
              value_169({
                clear: true,
                removeListener: true
              });
              resolve_3(items_22);
            }
          }
        }, function (arg1_97) {
          reject_3(arg1_97);
        }, 10000);
      } else {
        value_169 = director.onDataToUIRawWithTimeout(arg1_95, function (arg1_98) {
          var value_171 = director.parseEventToJSON(arg1_98.xml, false);
          if (value_171.iddevice != arg1_95 && value_171.iddevice != protocolId_2) return;
          if (value_171.data.devicecommand && value_171.data.devicecommand.command && value_171.data.devicecommand.command == "UPDATE_PROPERTY") {
            var value_172 = helper_8(value_171.data.devicecommand, value_171.iddevice);
            if (arg2_29.indexOf(value_172.name) != -1) {
              items_22.push(value_172);
              delete value_172.command;
            }
            if (items_22.length == arg2_29.length) {
              value_169({
                clear: true,
                removeListener: true
              });
              resolve_3(items_22);
            }
          }
        }, function (arg1_99) {
          reject_3(arg1_99);
        }, 10000);
      }
      director.sendDeviceCommandPromise(arg1_95, "GET_PROPERTIES", {});
      if (protocolId_2 != arg1_95) {
        director.sendDeviceCommandPromise(protocolId_2, "GET_PROPERTIES", {});
      }
    });
  };
  function helper_8(req_46, idArg_4) {
    var value_173 = {};
    if (req_46.params && req_46.params.param) {
      if (req_46.command) value_173.command = req_46.command;
      _.each(req_46.params.param, function (arg1_100) {
        if (arg1_100.name == "Name") value_173.name = arg1_100.value.static;
        if (arg1_100.name == "Value" && typeof arg1_100.value.static != "object") value_173.value = arg1_100.value.static;
        if (arg1_100.name == "Current" && typeof arg1_100.value.static != "object") value_173.current = arg1_100.value.static;
        if (arg1_100.name == "Attribs" && typeof arg1_100.value.static != "undefined") value_173.attribs = arg1_100.value.static;
        value_173.id = idArg_4;
      });
    }
    if (Object.keys(value_173).length > 0) return value_173; else return req_46;
  }
  function helper_9(arg1_101, arg2_30) {
    var value_174 = {};
    return helper_10(arg1_101, arg2_30).then(function (arg1_102) {
      for (var value_175 = 0; value_175 < arg1_102.length; value_175++) {
        var value_176 = arg1_102[value_175];
        value_174[value_176.name] = value_176;
      }
      return Promise.resolve(value_174);
    });
  }
  function helper_10(idArg_5, arg2_31) {
    function helper_24(arg1_103) {
      var c4soap_3 = rh.parser.toJson(arg1_103, {
        sanitize: false,
        object: true,
        coerce: arg2_31,
        excludeTags: rh.ItemExcludeTags
      }).c4soap;
      var items_23 = [];
      if (typeof c4soap_3.item == "undefined") return Promise.resolve(items_23);
      var config_3 = c4soap_3.item.devicedata.config;
      if (config_3 && config_3.properties && config_3.properties.property) {
        if (!Array.isArray(config_3.properties.property)) {
          config_3.properties.property = [config_3.properties.property];
        }
        items_23 = config_3.properties.property;
        for (var value_177 = 0; value_177 < items_23.length; value_177++) {
          items_23[value_177].id = idArg_5;
        }
      }
      return Promise.resolve(items_23);
    }
    return director.sendCommandPromise("GetItem", {
      iditem: idArg_5,
      filter: 0
    }, false).then(helper_24);
  }
  function helper_11(arg1_104, arg2_32, arg3_14) {
    return helper_9(arg1_104, arg3_14).then(function (arg1_105) {
      if (arg2_32.length == 0) {
        arg2_32 = Object.keys(arg1_105);
      }
      if (arg2_32.length == 0) {
        return Promise.resolve([]);
      }
      return exports.getDevicePropertiesV1(arg1_104, arg2_32, arg3_14).then(function (arg1_106) {
        for (var value_178 = 0; value_178 < arg1_106.length; value_178++) {
          var value_179 = arg1_106[value_178];
          arg1_105[value_179.name].value = value_179.value;
          arg1_105[value_179.name].attribs = value_179.attribs;
        }
        var value_180 = _.toArray(arg1_105);
        if (value_180 && value_180.length == 0) value_180 = arg1_106;
        return Promise.resolve(value_180);
      });
    });
  }
  exports.getPropertiesReqV1 = function (req_47, res_46) {
    var q_3 = req_47.locals.q;
    var fl_7 = req_47.locals.fl;
    var value_181 = true;
    if (req_47.query.hasOwnProperty("PARSEXML")) {
      value_181 = rh.stringToBoolean(req_47.query.PARSEXML);
    }
    var value_182 = true;
    if (req_47.query.hasOwnProperty("COERCE")) {
      value_182 = rh.stringToBoolean(req_47.query.COERCE);
    }
    var value_183 = false;
    if (req_47.query.hasOwnProperty("INITIALARRAY")) {
      value_183 = rh.stringToBoolean(req_47.query.INITIALARRAY);
    }
    var value_184 = true;
    if (req_47.query.hasOwnProperty("INITIALPROPERTIES")) {
      value_184 = rh.stringToBoolean(req_47.query.INITIALPROPERTIES);
    }
    var projItem_8 = req_47.locals.projItem;
    var value_185 = {};
    if (projItem_8.control == "lua_gen") {
      value_185[projItem_8.id] = true;
    }
    if (projItem_8.protocolControl == "lua_gen") {
      value_185[projItem_8.protocolId] = true;
    }
    let items_25 = [];
    if (req_47.query.hasOwnProperty("PROPERTIES")) {
      items_25 = req_47.query.PROPERTIES.split(/,/);
    }
    var value_186 = null;
    var SUBSCRIPTIONCLIENT_7 = req_47.query.SUBSCRIPTIONCLIENT;
    if (SUBSCRIPTIONCLIENT_7) {
      if (items_25.length > 0 && items_25[0] !== "") {
        if (value_185[projItem_8.id]) {
          q_3 = rh.combineQand(q_3, {
            devicecommand: {
              name: {
                $in: items_25
              }
            }
          });
        } else {
          const items_26 = [];
          _.each(items_25, arg1_107 => {
            items_26.push({
              [arg1_107]: {
                $exists: true
              }
            });
          });
          q_3 = rh.combineQand(q_3, {
            $or: items_26
          });
        }
      }
      value_186 = ev.addSubscription({
        route: req_47.baseUrl + req_47.path,
        url: req_47.originalUrl
      });
      var subscriptionId_4 = value_186.initSubscription(req_47);
      var value_187 = "OnDataToUIRaw";
      value_186.addEvent({
        kind: value_187,
        id: Number(projItem_8.id)
      });
      if (projItem_8.protocolId != projItem_8.id) value_186.addEvent({
        kind: value_187,
        id: Number(projItem_8.protocolId)
      });
      value_186.on(value_187, function (arg1_108) {
        if (value_185[arg1_108.iddevice] && arg1_108.xml.indexOf("UPDATE_PROPERTY") == -1) {
          return;
        }
        arg1_108 = director.parseEventToJSON(arg1_108.xml, value_182);
        _.each(arg1_108.data, function (arg1_109, arg2_33) {
          let value_188 = helper_8(arg1_109, arg1_108.iddevice);
          if (!value_188) {
            value_188 = "";
          }
          let value_189 = {};
          value_189.id = arg1_108.iddevice;
          value_189[arg2_33] = value_188;
          if (q_3) {
            if (rh.loadQ(q_3, [value_189]).length === 0) {
              return;
            }
          }
          if (fl_7 && Array.isArray(fl_7) && fl_7.length > 0) {
            value_189 = rh.filterItems(value_189, fl_7);
            if (!value_189 || Object.keys(value_189).length === 0) {
              return;
            }
          }
          if (value_181) {
            value_189 = rh.parseXMLinJSON(JSON.parse(JSON.stringify(value_189)));
          }
          value_186.emitToClient(value_189);
        });
      });
      value_186.on("end", function () {});
      value_186.on("start", function () {
        if (value_184) {
          if (value_185[projItem_8.id]) {
            helper_3(projItem_8.id, value_182).then(function (arg1_110) {
              if (q_3) {
                arg1_110 = rh.loadQ(q_3, arg1_110);
              }
              if (fl_7 && Array.isArray(fl_7) && fl_7.length > 0) {
                arg1_110 = rh.filterItems(arg1_110, fl_7);
              }
              if (value_183) value_186.emitToClient(arg1_110); else arg1_110.forEach(function (arg1_111) {
                value_186.emitToClient(arg1_111);
              });
            });
          } else {
            director.sendDeviceCommand(projItem_8.id, "GET_PROPERTIES", [], function (arg1_112, arg2_34) {
              var value_190 = rh.parser.toJson(arg2_34, {
                sanitize: false,
                object: true,
                coerce: value_182
              });
              var State_3 = value_190.c4soap.State;
              if (!State_3) State_3 = value_190.c4soap.state;
              if (q_3) {
                if (Array.isArray(State_3) && State_3.length > 0) {
                  State_3 = rh.loadQ(q_3, State_3);
                } else {
                  if (rh.loadQ(q_3, [State_3]).length === 0) {
                    return;
                  }
                }
              }
              if (fl_7 && Array.isArray(fl_7) && fl_7.length > 0) {
                State_3 = rh.filterItems(State_3, fl_7);
              }
              if (State_3 && Object.keys(State_3).length > 0) {
                value_186.emitToClient(State_3);
              }
            });
          }
          if (projItem_8.id != projItem_8.protocolId) {
            if (value_185[projItem_8.protocolId]) {
              helper_3(projItem_8.protocolId, value_182).then(function (arg1_113) {
                if (q_3) {
                  arg1_113 = rh.loadQ(q_3, arg1_113);
                }
                if (fl_7 && Array.isArray(fl_7) && fl_7.length > 0) {
                  arg1_113 = rh.filterItems(arg1_113, fl_7);
                }
                if (value_183) value_186.emitToClient(arg1_113); else arg1_113.forEach(function (arg1_114) {
                  value_186.emitToClient(arg1_114);
                });
              });
            } else {
              director.sendDeviceCommand(projItem_8.protocolId, "GET_PROPERTIES", [], function (arg1_115, arg2_35) {
                var value_191 = rh.parser.toJson(arg2_35, {
                  sanitize: false,
                  object: true,
                  coerce: value_182
                });
                var State_4 = value_191.c4soap.State;
                if (!State_4) State_4 = value_191.c4soap.state;
                if (q_3) {
                  if (Array.isArray(State_4) && State_4.length > 0) {
                    State_4 = rh.loadQ(q_3, State_4);
                  } else {
                    if (rh.loadQ(q_3, [State_4]).length === 0) {
                      return;
                    }
                  }
                }
                if (fl_7 && Array.isArray(fl_7) && fl_7.length > 0) {
                  State_4 = rh.filterItems(State_4, fl_7);
                }
                if (State_4 && Object.keys(State_4).length > 0) {
                  value_186.emitToClient(State_4);
                }
              });
            }
          }
        }
      });
      value_186.init(SUBSCRIPTIONCLIENT_7);
      res_46.send({
        subscriptionId: subscriptionId_4
      });
    } else {
      var items_24 = [];
      if (items_25.length > 0 && items_25[0] !== "") {
        q_3 = rh.combineQand(q_3, {
          name: {
            $in: items_25
          }
        });
      }
      helper_11(projItem_8.protocolId, items_25, value_182).then(function (items_24Arg) {
        items_24 = items_24Arg;
        if (projItem_8.id != projItem_8.protocolId) {
          return helper_11(projItem_8.id, items_25, value_182);
        }
        return Promise.resolve([]);
      }).then(function (arg1_116) {
        items_24 = items_24.concat(arg1_116);
        if (q_3) items_24 = rh.loadQ(q_3, items_24);
        if (fl_7 && Array.isArray(fl_7) && fl_7.length > 0) items_24 = rh.filterItems(items_24, fl_7);
        res_46.send(items_24);
      }).catch(function (error_11) {
        res_46.status(400).send({
          error: error_11.message
        });
      });
    }
  };
  router.get("/api/v1/items/:id([0-9]+)/properties", rh.requireAuth("/director-readonly"), rh.parseQ, director.checkDeviceId, exports.getPropertiesReqV1);
  router.get("/api/v1/items/:id([0-9]+)/properties/html", rh.requireAuth("/director-readonly"), director.checkDeviceId, function (req_48, res_47) {
    res_47.locals.query = req_48.query;
    var projItem_9 = req_48.locals.projItem;
    rh.genericSubscription(req_48, res_47);
  });
  router.get("/api/v1/items/:id([0-9]+)", rh.requireAuth("/director-readonly"), director.checkDeviceId, rh.parseQ, function (req_49, res_48) {
    var deviceId_6 = req_49.locals.deviceId;
    exports.getItemsReq(req_49, res_48, undefined, deviceId_6);
  });
  function helper_12(arg1_117, idNewParentArg, idBeforeItemArg, arg4_5) {
    var value_192 = "<c4soap name=\"MoveItem\" session=\"0\" operation=\"RWX\" category=\"composer\" async=\"True\"><param name=\"idItem\" type=\"number\">{0}</param><param name=\"idparent\" type=\"number\">{1}</param><param name=\"idbeforeitem\" type=\"number\">{2}</param></c4soap>";
    var value_193 = director.ItemTableIndexedByDevice[arg1_117];
    var value_194 = rh.onWithTimeout(director, "bProjectParsedByBroker", function (arg1_118) {
      var value_196 = director.ItemTableIndexedByDevice[arg1_117];
      if (!value_196) return;
      var value_197 = false;
      if (value_196.type == 7 && value_196.protocolId != value_196.id) {
        var value_198 = director.ItemTableIndexedByDevice[value_196.protocolId];
        if (value_198.parentId == idNewParentArg) value_197 = true;
      } else {
        if (value_196.parentId == idNewParentArg) value_197 = true;
      }
      if (value_197) {
        var value_199 = _.pick(value_196, ["id", "name", "siteId", "siteName", "buildingId", "buildingName", "floorId", "floorName", "roomId", "roomName"]);
        value_199.idNewParent = idNewParentArg;
        value_199.idBeforeItem = idBeforeItemArg;
        arg4_5(null, value_199);
        value_194({
          clear: true,
          removeListener: true
        });
      }
    }, function (arg1_119) {
      arg4_5({
        error: "Error moving item (" + arg1_119 + ")"
      });
    }, 10000);
    var id_2 = value_193.id;
    if (value_193.protocolId) id_2 = value_193.protocolId;
    var value_195 = value_192.format(id_2, idNewParentArg, idBeforeItemArg);
    director.c4soap(value_195, function (arg1_120, arg2_36) {
      logger.info("Sent item moved command ", arg1_117, "->", idNewParentArg);
    });
  }
  function helper_13(arg1_121, arg2_37, arg3_15) {
    var value_200 = "<c4soap name=\"EditItemName\" session=\"0\" operation=\"RWX\" category=\"composer\" async=\"False\"><param name=\"iditem\" type=\"number\">{0}</param><param name=\"name\" type=\"string\">{1}</param></c4soap>";
    var value_201 = director.ItemTableIndexedByDevice[arg1_121];
    if (value_201 && value_201.name == arg2_37) {
      logger.info("renameItem", arg2_37, ": ", value_201.name, "/", value_201.protocolName);
      if (value_201.protocolId == value_201.id && value_201.protocolName != arg2_37) {
        logger.warn("mismatched protocolName", value_201.protocolName, arg2_37);
      } else {
        var value_202 = _.pick(value_201, ["id", "name", "siteId", "siteName", "buildingId", "buildingName", "floorId", "floorName", "roomId", "roomName"]);
        arg3_15(null, value_202);
        return;
      }
    }
    var value_203 = rh.onWithTimeout(director, "bItemRenamed", function (arg1_122) {
      var value_205 = director.ItemTableIndexedByDevice[arg1_121];
      if (!value_205) return;
      if (value_205.name == arg2_37) {
        if (value_205.protocolId == value_205.id && value_205.protocolName != arg2_37) {
          logger.warn("mismatched protocolName", value_205.protocolName, arg2_37);
          return;
        }
        var value_206 = _.pick(value_205, ["id", "name", "siteId", "siteName", "buildingId", "buildingName", "floorId", "floorName", "roomId", "roomName"]);
        value_203({
          clear: true,
          removeListener: true
        });
        arg3_15(null, value_206);
      }
    }, function (arg1_123) {
      logger.warn("Error renaming item", arg1_123);
      arg3_15(arg1_123);
    }, 20000);
    try {
      var value_204 = value_200.format(arg1_121, arg2_37.encodeHTML());
      director.c4soap(value_204, function (arg1_124, arg2_38) {
        logger.info("Sent rename command ", arg1_121, "->", arg2_37);
        if (arg1_124) {
          throw arg1_124;
        }
      });
    } catch (error_12) {
      logger.warn("Error renaming item", error_12);
      value_203({
        clear: true,
        removeListener: true
      });
      arg3_15(error_12);
    }
  }
  function helper_14(arg1_125, arg2_39, arg3_16, arg4_6, arg5, arg6, arg7) {
    var value_207;
    let value_208 = {
      site: 2,
      building: 3,
      floor: 4,
      room: 8,
      agent: 9
    };
    value_207 = value_208[arg1_125];
    let AppId_2 = logger.AppId;
    let value_209 = "";
    if (arg6) {
      value_209 = "<config_data_file>" + arg6 + "</config_data_file>";
    }
    if (!arg4_6 && arg1_125 == "building") {
      arg4_6 = "locations_lg\\house.gif";
      arg5 = "locations_sm\\house.gif";
    }
    ;
    if (!arg4_6 && arg1_125 == "site") {
      arg4_6 = "locations_lg\\site3.gif";
      arg5 = "locations_sm\\site3.gif";
    }
    ;
    if (!arg4_6 && arg1_125 == "floor") {
      arg4_6 = "locations_lg\\main_first_floor.gif";
      arg5 = "locations_sm\\main_first_floor.gif";
    }
    ;
    if (!arg4_6 && arg1_125 == "room") {
      arg4_6 = "locations_lg\\room.gif";
      arg5 = "locations_sm\\room.gif";
    }
    ;
    if (!arg4_6 && arg1_125 == "agent") {
      arg4_6 = "devices_lg\\C4.gif";
      arg5 = "devices_sm\\C4.gif";
    }
    ;
    let value_210 = "";
    let value_211 = "";
    if (arg1_125 != "agent") {
      value_211 = "<param name=\"data\" type=\"string\"><item>\n         <itemdata>\n            <large_image>" + arg4_6 + "</large_image>\n            <small_image>" + arg5 + "</small_image>\n            " + value_209 + "\n            <tag>" + AppId_2 + "</tag>\n            </itemdata>\n            " + arg7 + "\n      </item></param>";
    } else {
      value_210 = "<param name=\"idagent\" type=\"number\">0</param>\n      <param name=\"c4z_name\" type=\"string\">" + arg6 + "</param>\n      ";
    }
    let value_212 = "<c4soap name=\"AddItem\" session=\"0\" operation=\"RWX\" category=\"composer\" async=\"False\">\n\t<param name=\"idparent\" type=\"number\">" + arg3_16 + "</param><param name=\"name\" type=\"string\">" + arg2_39.encodeHTML() + "</param>\n\t<param name=\"type\" type=\"number\">" + value_207 + "</param>\n   " + value_211 + "\n   " + value_210 + "\n   </c4soap>";
    return value_212;
  }
  function helper_15(arg1_126, arg2_40, arg3_17) {
    var value_213 = typeof arg2_40 == "undefined" || arg2_40 == "";
    if (!value_213) {
      var value_214 = director.ItemTableIndexedByDevice[arg2_40];
      if (!value_214) {
        arg3_17(new Error("Parent does not exist."));
        return;
      }
    }
    var items_27 = ["site", "building", "floor", "room", "device"];
    var value_215 = items_27.indexOf(arg1_126);
    if (value_215 > 0) {
      if (value_213) {
        var value_216 = sift({
          typeName: items_27[value_215 - 1]
        }, director.ItemTable)[0];
        if (value_216) {
          arg3_17(null, value_216.id);
        } else {
          helper_17(arg1_126, arg2_40, arg3_17);
        }
        return;
      } else {
        arg3_17(null, arg2_40);
      }
    } else arg3_17(null, 1);
  }
  function helper_16(arg1_127, arg2_41, arg3_18, arg4_7, arg5_2) {
    var parentId_2 = arg4_7.parentId;
    if (!parentId_2) parentId_2 = 1;
    let items_28 = ["site", "building", "floor", "room", "device"];
    var value_217 = items_28.indexOf(arg2_41);
    if (arg1_127 == arg2_41) {
      arg4_7.done = true;
      arg5_2();
      return;
    }
    var value_218 = director.Items.projectItems.find({
      typeName: arg2_41
    });
    value_218 = _.sortBy(value_218, arg2_41 + "Order");
    value_218 = value_218[0];
    if (!value_218 && !arg4_7.done) {
      helper_18(arg3_18, arg2_41, "", parentId_2, "", "", function (arg1_128) {
        if (arg1_128.error) {
          arg5_2(arg1_128);
          return;
        }
        arg4_7.parentId = arg1_128.id;
        arg5_2();
      });
      return;
    } else {
      if (value_218) {
        arg4_7.parentId = value_218.id;
      }
      if (items_28.indexOf(arg1_127) == value_217 + 1) {
        arg4_7.done = true;
      }
      arg5_2();
    }
  }
  function helper_17(arg1_129, arg2_42, arg3_19) {
    var value_219 = {
      parentId: arg2_42,
      done: false
    };
    async.series([function (arg1_130) {
      helper_16(arg1_129, "site", "Home", value_219, arg1_130);
    }, function (arg1_131) {
      helper_16(arg1_129, "building", "House", value_219, arg1_131);
    }, function (arg1_132) {
      helper_16(arg1_129, "floor", "Main", value_219, arg1_132);
    }, function (arg1_133) {
      helper_16(arg1_129, "room", "Room", value_219, arg1_133);
    }], function (arg1_134, arg2_43) {
      if (arg1_134) {
        arg3_19(arg1_134, null);
      } else {
        arg3_19(null, value_219.parentId);
      }
    });
  }
  function helper_18(arg1_135, arg2_44, arg3_20, arg4_8, arg5_3, arg6_2, arg7_2) {
    var value_220 = "";
    if (arg2_44 && arg2_44.toLowerCase() == "room") {
      arg3_20 = "roomdevice.c4i";
      if (fs.existsSync(Path.join(config.get("c4iLocation"), "roomdevice.c4i"))) value_220 = fs.readFileSync(Path.join(config.get("c4iLocation"), arg3_20)); else value_220 = fs.readFileSync(arg3_20);
    } else if (arg2_44 && arg2_44.toLowerCase() == "agent") {
      let driverInfo = driverWatcher.getDriverInfo(arg3_20);
      arg1_135 = driverInfo.name;
    }
    var value_221 = helper_14(arg2_44, arg1_135, arg4_8, arg5_3, arg6_2, arg3_20, value_220);
    director.c4soap(value_221, function (arg1_136, arg2_45) {
      if (arg1_136) {
        arg7_2({
          error: arg1_136
        });
        return;
      }
      var value_222 = rh.parser.toJson(arg2_45, {
        sanitize: false,
        object: true
      });
      var $t_2 = value_222.c4soap.$t;
      var value_223 = rh.onWithTimeout(director, "bOnItemAdded", function (arg1_137) {
        var value_224 = director.ItemTableIndexedByDevice[$t_2];
        if (!value_224) return;
        logger.info("Added item ", $t_2);
        value_223({
          clear: true,
          removeListener: true
        });
        arg7_2({
          id: $t_2
        });
      }, function (arg1_138) {
        arg7_2({
          error: "Error adding item (" + arg1_138 + ")"
        });
      }, 20000);
    });
  }
  router.post("/api/v1/items", rh.requireAuth("/director"), driverWatcher.scanDriversMiddleWare, function (req_50, res_49) {
    var parentId_3 = req_50.body.parentId;
    var filename_3 = req_50.body.filename;
    var type_2 = req_50.body.type;
    var name_2 = req_50.body.name;
    var largeImage_2 = req_50.body.largeImage;
    var smallImage_2 = req_50.body.smallImage;
    var address_2 = req_50.body.address;
    var number_10 = Number(req_50.body.addressType);
    var searchType_2 = req_50.body.searchType;
    if (typeof address_2 != "undefined" && isNaN(number_10)) {
      res_49.status(400).send({
        error: "Invalid address type specified: " + req_50.body.addressType
      });
      return;
    }
    if (typeof type_2 == "undefined") {
      res_49.status(400).send({
        error: "Must supply a type."
      });
      return;
    }
    if (type_2 == "agent") {
      parentId_3 = 1;
    }
    if (["device", "room", "floor", "building", "site", "agent"].indexOf(type_2) == -1) {
      res_49.status(400).send({
        error: "Invalid type selected.  Type must be one of ['device','room','floor','building','site','agent']"
      });
      return;
    }
    if (typeof filename_3 == "undefined" && ["device"].indexOf(type_2) != -1) {
      res_49.status(400).send({
        error: "Must specify a driver filename."
      });
      return;
    }
    async.series([function (arg1_139) {
      if (address_2) {
        var value_225 = networkBindingManager.idForUUIDInProject(address_2);
        if (value_225) {
          arg1_139({
            error: "Device with UUID " + address_2 + " already in project with id " + value_225
          });
          return;
        }
      }
      arg1_139();
    }, function (arg1_140) {
      helper_15(type_2, parentId_3, function (arg1_141, parentId_3Arg) {
        if (arg1_141) {
          arg1_140(arg1_141);
        } else {
          parentId_3 = parentId_3Arg;
          arg1_140();
        }
      });
    }, function (arg1_142) {
      if (["room", "floor", "building", "site", "agent"].indexOf(type_2) == -1) {
        arg1_142();
        return;
      }
      helper_18(name_2, type_2, filename_3, parentId_3, largeImage_2, smallImage_2, function (arg1_143) {
        logger.debug("addItem:", arg1_143);
        if (arg1_143.error) {
          arg1_142(arg1_143);
          return;
        } else {
          arg1_142(null, arg1_143);
        }
      });
    }, function (arg1_144) {
      if (type_2 != "device") {
        arg1_144();
        return;
      }
      var value_226 = false;
      var callback_17 = function () {
        var value_227 = "c4i_name";
        if (filename_3 == "wirelessmusic_bridge_ip.c4i") filename_3 = "wireless_music_bridge.c4z";
        if (filename_3 == "TuneIn.c4i") filename_3 = "TuneIn.c4z";
        if (filename_3 == "c4_therm.c4i") filename_3 = "control4_thermostat_c4therm.c4z";
        if (filename_3.toLowerCase().indexOf(".c4z") != -1) value_227 = "c4z_name";
        var value_228 = "<c4soap name=\"AddDevice\" session=\"0\" operation=\"RWX\" category=\"composer\" async=\"False\">" + "<param name=\"idparent\" type=\"number\">{0}</param><param name=\"name\" type=\"string\"></param>" + "<param name=\"{2}\" type=\"string\">{1}</param></c4soap>";
        var value_229 = value_228.format(parentId_3, filename_3, value_227);
        logger.info("Adding device: ", value_229);
        director.c4soap(value_229, function (arg1_145, arg2_46) {
          if (arg1_145) {
            arg1_144(arg1_145);
            return;
          }
          var value_230 = rh.parser.toJson(arg2_46, {
            sanitize: false,
            object: true
          });
          if (value_230.c4soap.devices) {
            var devices_2 = value_230.c4soap.devices;
            var protocol_2 = devices_2.protocol;
            var value_231;
            var proxy_2 = devices_2.proxy;
            if (typeof proxy_2 == "undefined") proxy_2 = [protocol_2];
            if (!Array.isArray(proxy_2)) proxy_2 = [proxy_2];
            value_231 = proxy_2[0];
            logger.info("Adding Device to broker", JSON.stringify(devices_2));
            var callback_18 = function (arg1_146) {
              if (typeof address_2 == "undefined") {
                if (typeof name_2 != "undefined" && name_2 != null && name_2 != "") {
                  helper_13(value_231, name_2, function (arg1_147, arg2_47) {
                    if (arg1_147) arg1_144(arg1_147); else arg1_144(null, {
                      id: devices_2,
                      name: arg1_146.name
                    });
                  });
                } else {
                  logger.info("No name provided, so keeping default name");
                  arg1_144(null, {
                    id: devices_2,
                    name: arg1_146.name
                  });
                }
              } else {
                logger.info("Manual/SDDP identify: ", protocol_2, address_2, number_10, searchType_2);
                networkBindingManager.manualIdentify(protocol_2, address_2, number_10, searchType_2, function (arg1_148, arg2_48) {
                  helper_13(value_231, name_2, function (arg1_149, arg2_49) {
                    if (arg1_149) arg1_144(arg1_149); else {
                      arg1_144(null, {
                        id: devices_2
                      });
                      logger.info("Added item (b)", protocol_2, " and created binding.", "name: ", name_2);
                    }
                  });
                });
              }
            };
            var value_232 = rh.onWithTimeout(director, "bOnItemAdded", function (arg1_150) {
              let value_235 = true;
              for (let value_236 of proxy_2) {
                if (typeof director.ItemTableIndexedByDevice[value_236] == "undefined") value_235 = false;
              }
              if (value_235) {
                logger.info("Added all proxies for " + value_231);
                callback_18(director.ItemTableIndexedByDevice[value_231]);
                value_232({
                  clear: true,
                  removeListener: true
                });
              }
            }, function (arg1_151) {
              logger.error(arg1_151);
              arg1_144(arg1_151);
            }, 120000);
          } else {
            var error_13 = value_230.c4soap.error;
            if (!error_13) error_13 = value_230.c4soap.$t;
            logger.info("Tried to add, but failed.  Attempting to download.\n", error_13);
            if (value_226 == false && error_13.indexOf("Unable to load driver") != -1) {
              value_226 = true;
              logger.info("Getting remote driver file: ", filename_3);
              var value_233;
              var value_234;
              driver.downloadSolr(filename_3).then(function (value_234Arg) {
                value_234 = value_234Arg;
                return driver.parseDriverFile(value_234);
              }).then(function (value_233Arg) {
                value_233 = value_233Arg;
                return driverWatcher.addDriverFile(value_234);
              }).then(function () {
                return driver.addDependentDrivers(value_233, []);
              }).then(function () {
                callback_17();
              }).catch(function (error_14) {
                arg1_144(error_14);
              });
            } else {
              arg1_144(arg1_145);
            }
          }
        });
      };
      var items_29 = [];
      if (typeof filename_3 == "string") items_29 = filename_3.split(/\//);
      if (items_29.length > 1) {
        driverWatcher.addDriverFile(filename_3).then(function () {
          filename_3 = items_29[items_29.length - 1];
          callback_17();
        }).catch(function (error_15) {
          res_49.status(400).send({
            error: error_15
          });
        });
      } else {
        callback_17();
      }
    }], function (arg1_152, arg2_50) {
      if (arg1_152) {
        res_49.status(400).send({
          error: arg1_152.message,
          stack: arg1_152.stack
        });
        return;
      }
      var value_237 = _.without(arg2_50, undefined);
      res_49.send(value_237[value_237.length - 1]);
    });
  });
  router.put("/api/v1/items/identification", rh.requireAuth("/director"), function (req_51, res_50) {
    var command_5 = req_51.body.command;
    if (!command_5) {
      res_50.status(400).send({
        error: "No command specified"
      });
      return;
    }
    if (command_5 == "cancel") {
      logger.info("Canceling zigbee identify.");
      networkBindingManager.cancelIdentify();
      res_50.send({
        status: "Identify Cancelled"
      });
    } else {
      res_50.status(400).send({
        error: "Unknown command specified"
      });
    }
  });
  router.put("/api/v1/items/:id([0-9]+)", rh.requireAuth("/director"), director.checkDeviceId, function (req_52, res_51) {
    const keys_2 = Joi.object().keys({
      name: Joi.string(),
      parentId: Joi.number(),
      idBeforeItem: Joi.number()
    });
    const value_238 = Joi.validate(req_52.body, keys_2);
    if (value_238.error) {
      return res_51.status(400).send({
        error: value_238.error.message
      });
    }
    let deviceId_7 = req_52.locals.deviceId;
    var parentId_4 = req_52.body.parentId;
    var name_3 = req_52.body.name;
    var idBeforeItem_2 = req_52.body.idBeforeItem;
    var projItem_10 = req_52.locals.projItem;
    if (typeof idBeforeItem_2 == "undefined") idBeforeItem_2 = "0";
    if (parentId_4 == projItem_10.parentId) {
      if (idBeforeItem_2 == projItem_10.deviceOrder) parentId_4 = undefined;
    }
    var Promise_2 = new Promise(function (resolve_4, reject_4) {
      if (typeof name_3 !== "undefined") {
        helper_13(deviceId_7, name_3, function (arg1_153, arg2_51) {
          if (arg1_153) reject_4(arg1_153); else resolve_4(arg2_51);
        });
      } else {
        resolve_4();
      }
    });
    var Promise_3 = new Promise(function (resolve_5, reject_5) {
      if (projItem_10.type == 7) {
        deviceId_7 = projItem_10.protocolId;
        projItem_10 = director.ItemTableIndexedByDevice[deviceId_7];
      }
      if (projItem_10.type == 7 && projItem_10.parentId != projItem_10.roomId) parentId_4 = undefined;
      if (typeof parentId_4 !== "undefined") {
        helper_12(deviceId_7, parentId_4, idBeforeItem_2, function (arg1_154, arg2_52) {
          if (arg1_154) reject_5(arg1_154); else resolve_5(arg2_52);
        });
      } else {
        resolve_5();
      }
    });
    Promise.all([Promise_2, Promise_3]).then(function (arg1_155) {
      logger.info("Rename/move complete.");
      var items_30 = [];
      _.each(arg1_155, function (arg1_156) {
        if (arg1_156) items_30.push(arg1_156);
      });
      res_51.send(items_30);
    }).catch(function (error_16) {
      res_51.status(400).send(error_16);
    });
  });
  router.delete("/api/v1/items/:id([0-9]+)", rh.requireAuth("/director"), director.checkDeviceId, function (req_53, res_52) {
    var value_239;
    value_239 = req_53.locals.deviceId;
    var value_240 = "<c4soap name=\"RemoveItem\" session=\"0\" operation=\"RWX\" category=\"composer\" async=\"True\"><param name=\"iditem\" type=\"number\">{0}</param></c4soap>";
    var value_241 = director.Items.projectItems.find({
      protocolId: value_239
    })[0];
    if (!value_241) {
      value_241 = director.ItemTableIndexedByDevice[value_239];
      if (value_241) {
        logger.info("Delete item passed in proxy id, using id", value_239);
      } else {
        res_52.status(400).send({
          error: "Unable to remove item " + value_239
        });
        return;
      }
    }
    var protocolId_3 = value_241.protocolId;
    if (!protocolId_3) protocolId_3 = value_241.id;
    var value_242 = rh.onWithTimeout(director, "bProjectParsedByBroker", function (arg1_157) {
      if (arg1_157.id == protocolId_3 && arg1_157.status == "removed") {
        var value_244 = director.DeviceZServersTable.indexOf(protocolId_3);
        if (value_244 != -1) director.DeviceZServersTable.splice(protocolId_3, 1);
        res_52.send({
          status: "Deleted"
        });
        value_242({
          clear: true,
          removeListener: true
        });
      }
    }, function (arg1_158) {
      res_52.status(400).send({
        error: "Error removing item (" + arg1_158 + ")"
      });
    }, 60000);
    var value_243 = value_240.format(protocolId_3);
    director.c4soap(value_243, function (arg1_159, arg2_53) {
      logger.info("Sent remove command ", value_239);
    });
  });
  router.get("/api/v1/items/:id([0-9]+)/identification", rh.requireAuth("/director"), director.checkDeviceId, function (req_54, res_53) {
    var projItem_11 = req_54.locals.projItem;
    var protocolId_4 = projItem_11.protocolId;
    if (projItem_11.typeName != "device") {
      res_53.status(400).send({
        error: "Only items of type 'device' can be identified"
      });
      return;
    }
    director.sendCommand("GetItem", {
      iditem: protocolId_4,
      filter: 0
    }, false, function (arg1_160, arg2_54) {
      var value_245 = {
        identifyText: "Please Identify device according to manufacturer's instructions.",
        identifyImage: ""
      };
      try {
        var c4soap_4 = rh.parser.toJson(arg2_54, {
          sanitize: false,
          object: true,
          coerce: true,
          excludeTags: rh.ItemExcludeTags
        }).c4soap;
        var config_4 = c4soap_4.item.devicedata.config;
        if (config_4 && config_4.identify_image) value_245.identifyImage = config_4.identify_image;
        if (config_4 && config_4.identify_text) value_245.identifyText = config_4.identify_text;
        res_53.send(value_245);
      } catch (error_17) {
        logger.info(error_17);
        res_53.send(value_245);
      }
    });
  });
  router.get("/api/v1/items/:id([0-9]+)/identification/html", rh.requireAuth("/director"), director.checkDeviceId, function (req_55, res_54) {
    res_54.locals.query = req_55.query;
    var protocolId_5 = req_55.locals.projItem.protocolId;
    res_54.render("identifyDevice", {
      title: "Identify Device",
      deviceId: protocolId_5,
      open: "<*",
      close: "*>"
    });
  });
  router.delete("/api/v1/items/:id([0-9]+)/identification", rh.requireAuth("/director"), director.checkDeviceId, function (req_56, res_55) {
    var projItem_12 = req_56.locals.projItem;
    var protocolId_6 = projItem_12.protocolId;
    function helper_25(arg1_161, arg2_55) {
      var value_248 = rh.onWithTimeout(director, "OnNetworkBindingRemoved", function (arg1_162) {
        if (arg1_162.iddevice == projItem_12.protocolId && arg1_162.idbinding == arg1_161.networkbindingid) {
          arg2_55(null, {
            status: "Disconnected"
          });
          value_248({
            clear: true,
            removeListener: true
          });
        }
      }, function (arg1_163) {
        arg2_55(arg1_163, null);
      }, 25000);
      logger.info("Disconnecting device ", protocolId_6);
      director.sendCommand("RemoveNetworkBinding", {
        iddevice: protocolId_6,
        networkbindingid: arg1_161.networkbindingid
      }, false, function (arg1_164, arg2_56) {});
    }
    let value_246 = networkBindingManager.netbindings.find({
      deviceid: projItem_12.protocolId
    });
    for (let value_247 of value_246) {
      const items_31 = [rh.AddressType.AT_ZIGBEE, rh.AddressType.AT_ZWAVE, rh.AddressType.AT_UUID, rh.AddressType.AT_SSL, rh.AddressType.AT_IP, rh.AddressType.AT_SSL_HOSTNAME, rh.AddressType.AT_HOSTNAME];
      if (items_31.includes(value_247.addresstype)) {
        helper_25(value_247, function (arg1_165, arg2_57) {
          if (arg1_165) res_55.status(400).send({
            error: arg1_165
          }); else res_55.send(arg2_57);
          return;
        });
      }
    }
    ;
  });
  router.post("/api/v1/items/:id([0-9]+)/identification", rh.requireAuth("/director"), director.checkDeviceId, (req_57, res_56) => {
    try {
      let deviceId_8 = req_57.locals.deviceId;
      const projItem_13 = req_57.locals.projItem;
      if (projItem_13) {
        const value_250 = director.ItemTable.find(arg1_166 => arg1_166.protocolId === projItem_13.protocolId && arg1_166.proxyOrder === 1);
        if (value_250 && value_250.protocolId) {
          deviceId_8 = value_250.protocolId;
        }
      }
      let value_249 = {};
      const SubscriptionClient_2 = req_57.body.SubscriptionClient;
      if (SubscriptionClient_2) {
        const value_251 = callback(SubscriptionClient_2, value_249, req_57, deviceId_8);
        return res_56.send(value_251);
      } else {
        callback_2(req_57.body, deviceId_8, value_249);
        return res_56.send({
          status: "Sent identify request to " + deviceId_8
        });
      }
    } catch (error_18) {
      logger.error(error_18.message);
      return res_56.status(400).send({
        error: error_18.message
      });
    }
  });
  const callback = (arg1_167, arg2_58, req_58, arg4_9) => {
    arg2_58 = ev.addSubscription({
      route: req_58.baseUrl + req_58.path,
      url: req_58.originalUrl
    });
    const subscriptionId_5 = arg2_58.initSubscription(req_58);
    arg2_58.addEvent({
      OnSystemEvent: "OnDeviceIdentified"
    });
    arg2_58.addEvent({
      OnSystemEvent: "OnDeviceAlreadyIdentified"
    });
    arg2_58.addEvent({
      OnSystemEvent: "OnNetworkBindingAdded"
    });
    let value_252 = false;
    arg2_58.on("OnSystemEvent", arg1_168 => {
      if (arg1_168.evtName === "OnDeviceIdentified") {
        if (arg1_168.iddevice === arg4_9 && !value_252) {
          arg2_58.emitToClient({
            status: "Identified",
            address: arg1_168.type,
            deviceId: arg1_168.iddevice,
            networkbindingid: arg1_168.idbinding
          });
        }
      }
      if (arg1_168.evtName === "OnNetworkBindingAdded") {
        if (arg1_168.iddevice === arg4_9) {
          arg2_58.emitToClient({
            status: "Added Network Binding",
            address: arg1_168.address,
            addressType: arg1_168.addresstype,
            deviceId: arg1_168.iddevice,
            networkbindingid: arg1_168.idbinding
          });
        }
      }
      if (arg1_168.evtName === "OnDeviceAlreadyIdentified") {
        value_252 = true;
        arg2_58.emitToClient({
          status: "AlreadyIdentified",
          deviceId: arg1_168.iddevice
        });
      }
    });
    arg2_58.on("end", () => {
      logger.info("Canceling zigbee identify.");
      networkBindingManager.cancelIdentify();
    });
    arg2_58.on("start", () => {
      try {
        callback_2(req_58.body, arg4_9, arg2_58);
      } catch (error_19) {
        arg2_58.emitToClient({
          error: error_19.message
        });
        throw error_19;
      }
    });
    arg2_58.init(arg1_167);
    return {
      subscriptionId: subscriptionId_5
    };
  };
  const callback_2 = (arg1_169, arg2_59, arg3_21) => {
    try {
      const value_253 = networkBindingManager.netbindings.find({
        deviceid: arg2_59
      })[0];
      if (!value_253) {
        throw new Error("No bindings found for deviceId: " + arg2_59);
      }
      if (typeof value_253.addr === "object") {
        value_253.addr = "";
      }
      if (arg3_21 && arg3_21.emitToClient) {
        arg3_21.emitToClient({
          status: "Current",
          address: value_253.addr,
          addressType: value_253.addresstype,
          uuid: value_253.uuid,
          deviceId: value_253.deviceid,
          networkbindingid: value_253.networkbindingid
        });
      }
      switch (value_253.addresstype) {
        case rh.AddressType.AT_ZIGBEE:
          return callback_3(arg2_59, value_253.networkbindingid, arg1_169.address, arg1_169.searchtype, arg1_169.zserverid);
        case rh.AddressType.AT_ZWAVE:
          return callback_4(arg2_59, value_253.networkbindingid, arg3_21);
        case rh.AddressType.AT_UUID:
        case rh.AddressType.AT_IP:
        case rh.AddressType.AT_HOSTNAME:
        case rh.AddressType.AT_SSL:
        case rh.AddressType.AT_SSL_HOSTNAME:
          return callback_5(arg2_59, value_253.networkbindingid, arg1_169.address, value_253.addresstype);
        default:
          throw new Error("Unsupported address type");
      }
    } catch (error_20) {
      throw error_20;
    }
  };
  const callback_3 = (arg1_170, arg2_60, arg3_22, arg4_10, arg5_4) => {
    try {
      if (arg3_22) {
        if (!arg4_10) {
          throw new Error("Must supply a search type when manually identifying zigbee devicee");
        }
        logger.info("Attempting to manually identify zigbee device at address " + arg3_22 + " using search type " + arg4_10);
        return networkBindingManager.manualIdentify(arg1_170, arg3_22, rh.AddressType.AT_ZIGBEE, arg4_10, (arg1_171, arg2_61) => {
          if (arg1_171) {
            throw arg1_171;
          }
          logger.info("ZigbeeIdentification: Manualy identifiy request sent for device: " + arg1_170);
        });
      } else {
        let items_32 = [];
        if (arg5_4 && !isNaN(Number(arg5_4))) {
          if (director.DeviceZServersTable.indexOf(Number(arg5_4)) !== -1) {
            items_32 = [Number(arg5_4)];
          } else {
            throw new Error("zserver not found");
          }
        } else {
          items_32 = director.DeviceZServersTable;
        }
        if (!items_32 || items_32.length === 0) {
          throw new Error("No zservers to identify device on");
        }
        items_32.forEach(arg1_172 => {
          logger.info("Allow zigbee join on " + arg1_172);
          director.sendCommand("AllowZigbeeJoin", {
            iddevice: arg1_172,
            timeout: 254
          }, false, (arg1_173, arg2_62) => {
            if (arg1_173) {
              throw arg1_173;
            }
            return networkBindingManager.Identify(arg1_170, arg2_60, (arg1_174, arg2_63) => {
              if (arg1_174) {
                throw arg1_174;
              }
              logger.info("ZigbeeIdentification: Identify request sent for device: " + arg1_170);
            });
          });
        });
      }
    } catch (error_21) {
      throw error_21;
    }
  };
  const callback_4 = (arg1_175, arg2_64, arg3_23) => {
    try {
      const zwaveConvenience = require("./zwaveConvenience.js");
      if (arg3_23 && Object.keys(arg3_23).length) {
        zwaveConvenience.listenForZwaveMessage(arg3_23, arg1_176 => {
          if (arg1_176.command === "AddRemoveNodeMsg" && arg1_176.timeout > 0 && typeof arg1_176.device === "undefined") {
            arg3_23.emitToClient({
              status: "Zwave Add Node Initiated",
              timeout: arg1_176.timeout
            });
          }
        });
      }
      logger.info("Identifying zwave device.");
      return networkBindingManager.Identify(arg1_175, arg2_64, arg1_177 => {
        if (arg1_177) {
          throw arg1_177;
        }
        logger.info("ZwaveIdentification: Identify request sent for device: " + arg1_175);
      });
    } catch (error_22) {
      throw error_22;
    }
  };
  const callback_5 = (arg1_178, arg2_65, arg3_24, arg4_11) => {
    try {
      if (!arg3_24) {
        logger.info("Opening for sddp identify of IP device");
        return networkBindingManager.Identify(arg1_178, arg2_65, arg1_179 => {
          if (arg1_179) {
            throw arg1_179;
          }
          logger.info("IpIdentification: Identify request sent for device: " + arg1_178);
        });
      } else {
        const value_254 = callback_6(arg3_24, arg4_11);
        let value_255 = "";
        if (value_254 === rh.AddressType.AT_UUID) {
          director.sendCommand("GetPhysicalDevices", {}, false, (arg1_180, arg2_66) => {
            if (arg1_180) {
              throw arg1_180;
            }
            const physicaldevices_2 = rh.parser.toJson(arg2_66, {
              sanitize: false,
              object: true
            }).c4soap.physicaldevices;
            if (!physicaldevices_2) {
              throw new Error("physicalDevices is null or undefined");
            } else {
              let physicaldevice_2 = physicaldevices_2.physicaldevice;
              if (!Array.isArray(physicaldevice_2)) {
                physicaldevice_2 = [physicaldevice_2];
              }
              let value_256 = false;
              physicaldevice_2.forEach(arg1_181 => {
                if (arg1_181.uuid === arg3_24) {
                  value_255 = arg1_181.devicetype;
                  value_256 = true;
                  return;
                }
              });
              if (!value_256) {
                throw new Error("Unable to find UUID in physical devices table. Unable to discover devicetype");
              } else {
                logger.info("Manual Identify SDDP using sddpType: " + value_255);
                return networkBindingManager.manualIdentify(arg1_178, arg3_24, value_254, value_255, arg1_182 => {
                  if (arg1_182) {
                    throw arg1_182;
                  }
                  logger.info("IpIdentification: Manualy identifiy request sent for device: " + arg1_178);
                });
              }
            }
          });
        } else {
          logger.info("Manual Identify using addressType: " + value_254);
          return networkBindingManager.manualIdentify(arg1_178, arg3_24, value_254, value_255, (arg1_183, arg2_67) => {
            if (arg1_183) {
              throw arg1_183;
            }
            logger.info("IpIdentification: Manualy identifiy request sent for device: " + arg2_67);
          });
        }
      }
    } catch (error_23) {
      throw error_23;
    }
  };
  const callback_6 = (arg1_184, arg2_68) => {
    if (!arg1_184) {
      return 0;
    }
    if (arg1_184.includes(":")) {
      return rh.AddressType.AT_UUID;
    } else if ((/(\d+)\.(\d+)\.(\d+)\.(\d+)/gm).exec(arg1_184)) {
      if (arg2_68 === rh.AddressType.AT_SSL || arg2_68 === rh.AddressType.AT_SSL_HOSTNAME) {
        return rh.AddressType.AT_SSL;
      } else {
        return rh.AddressType.AT_IP;
      }
    } else {
      if (arg2_68 === rh.AddressType.AT_SSL || arg2_68 === rh.AddressType.AT_SSL_HOSTNAME) {
        return rh.AddressType.AT_SSL_HOSTNAME;
      } else {
        return rh.AddressType.AT_HOSTNAME;
      }
    }
  };
  router.get("/api/v1/items/:id([0-9]+)/xml", rh.requireAuth("/director-readonly"), director.checkDeviceId, function (req_59, res_57) {
    var items_33 = [];
    director.sendCommand("GetItem", {
      iditem: req_59.locals.deviceId,
      filter: 0
    }, false, function (arg1_185, arg2_69) {
      res_57.header({
        "content-type": "text/xml"
      });
      res_57.send(arg2_69);
    });
  });
  router.get("/api/v1/items/:id([0-9]+)/json", rh.requireAuth("/director-readonly"), director.checkDeviceId, function (req_60, res_58) {
    var items_34 = [];
    director.sendCommand("GetItem", {
      iditem: req_60.locals.deviceId,
      filter: 0
    }, false, function (arg1_186, arg2_70) {
      res_58.header({
        "content-type": "application/json"
      });
      let value_257 = rh.parser.toJson(arg2_70, {
        sanitize: true,
        object: true,
        coerce: true,
        reversible: true,
        arrayNotation: true
      });
      res_58.send(value_257.c4soap.item);
    });
  });
  router.get("/api/v1/items/:id([0-9]+)/variables", rh.requireAuth("/director-readonly"), rh.parseQ, director.checkDeviceId, function (req_61, res_59) {
    exports.itemVariablesReq(req_61, res_59, undefined, req_61.locals.deviceId);
  });
  router.get("/api/v1/items/:id([0-9]+)/variables/html", rh.requireAuth("/director-readonly"), director.checkDeviceId, rh.genericSubscription);
  exports.itemDataToUI = function (req_62, arg2_71) {
    if (!req_62.locals) req_62.locals = {};
    var id_3 = req_62.locals.id;
    if (!id_3) id_3 = Number(req_62.params.id);
    if (!Number.isNaN(Number(id_3))) {
      id_3 = Number(id_3);
      var value_258 = null;
      value_258 = director.ItemTableIndexedByDevice[id_3];
      if (!value_258) {
        arg2_71.status(400).send({
          error: "item not found"
        });
        return;
      }
      var commandCacheFilename_2 = ph.getCommandCacheFilename(value_258);
      arg2_71.routeMetaData = {
        type: "datatoui",
        proxy: value_258.proxy,
        filename: commandCacheFilename_2
      };
      if (value_258.protocolId == value_258.id || !value_258.protocolId) exports.subscribeDataToUI(req_62, arg2_71, [String(value_258.id)]); else exports.subscribeDataToUI(req_62, arg2_71, [String(value_258.id), String(value_258.protocolId)]);
    }
  };
  router.get("/api/v1/items/:id([0-9]+)/datatoui", rh.requireAuth("/director-readonly"), rh.parseQ, director.checkDeviceId, exports.itemDataToUI);
  router.get("/api/v1/items/:id([0-9]+)/datatoui/html", rh.requireAuth("/director-readonly"), director.checkDeviceId, rh.genericSubscription);
  router.delete("/api/v1/items", rh.requireAuth("/director"), function (req_63, res_60) {
    var confirm_2 = req_63.body.confirm;
    if (!confirm_2) {
      res_60.status(400).send({
        error: "Must pass confirm flag when clearing project."
      });
      logger.info("Must pass confirm flag when clearing project.");
      return;
    }
    var value_259 = rh.onWithTimeout(director, "bProjectNew", function (arg1_187) {
      value_259({
        clear: true,
        removeListener: true
      });
      logger.info("Project Cleared.");
      res_60.send({});
    }, function (arg1_188) {
      res_60.status(400).send({
        error: "Error clearing project (" + arg1_188 + ")"
      });
    }, 40000);
    async.series([function (arg1_189) {
      sysman.Request({
        command: "disable zserver2"
      }, function (arg1_190, arg2_72) {
        logger.info("sysman responded zserver disabled.");
      });
      arg1_189();
    }, function (arg1_191) {
      sysman.Request({
        command: "disable zap"
      }, function (arg1_192, arg2_73) {
        logger.info("sysman responded zap disabled.");
      });
      arg1_191();
    }, function (arg1_193) {
      director.sendCommand("New", {}, false, function (arg1_194, arg2_74) {
        logger.info("Sent command to clear project.");
        arg1_193();
      });
    }], function (arg1_195, arg2_75) {
      if (arg1_195) {
        arg2_75.status(400).send({
          error: "Error clearing project: " + arg1_195.message
        });
        value_259({
          clear: true,
          removeListener: true
        });
      }
    });
  });
}
