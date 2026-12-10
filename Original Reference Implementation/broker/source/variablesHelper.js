// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var Promise = require("bluebird");
var _ = require("lodash");
var sift = require("sift");
var rh = require("./routeHelper.js");
var director = null;
var sysman = null;
var driverWatcher = null;
var ev = null;
var logger = null;
var driver = null;
var dsc;
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  logger = require("./logger");
  dsc = Promise.promisify(director.sendCommand);
};
var parseVariable = exports.parseVariable = function (variable) {
  var value_2 = director.ItemTableIndexedByDevice[variable.id];
  if (value_2) {
    var value_3 = {
      id: variable.id,
      varName: variable.varName,
      type: variable.type,
      hidden: variable.hidden,
      value: variable.value,
      variableId: variable.variableId,
      name: value_2.name,
      roomName: value_2.roomName,
      floorName: value_2.floorNme,
      siteName: value_2.siteName,
      buildingName: value_2.buildingName,
      timeIn: variable.timeIn,
      timeEmitted: variable.timeEmitted
    };
    return value_3;
  }
};
exports.siftItemVariables = function (variableQuery, itemQuery) {
  return exports.siftItems(itemQuery).then(function (arg1) {
    return exports.siftVariables(arg1, variableQuery);
  });
};
exports.siftItems = function (itemQuery_2) {
  return new Promise(function (resolve_2, reject) {
    var value_4 = null;
    var value_5 = null;
    if (typeof itemQuery_2 != "undefined") {
      value_4 = sift(itemQuery_2, director.ItemTable);
      value_5 = _.union(_.map(value_4, "protocolId"), _.map(value_4, "id"));
    } else {
      value_5 = _.union(_.map(director.ItemTable, "protocolId"), _.map(director.ItemTable, "id"));
    }
    resolve_2(value_5);
  });
};
exports.siftVariables = function (deviceIds, variableQuery_2) {
  if (typeof variableQuery_2 != "undefined") return Promise.resolve(sift({
    $and: [{
      id: {
        $in: deviceIds
      }
    }, variableQuery_2]
  }, director.VariablesTable)); else return Promise.resolve(sift({
    id: {
      $in: deviceIds
    }
  }, director.VariablesTable));
};
exports.siftAndParseVariables = function (variableQuery_3, itemQuery_3) {
  return exports.siftItemVariables(variableQuery_3, itemQuery_3).then(function (arg1_2) {
    var value_6 = {};
    return Promise.map(arg1_2, function (arg1_3) {
      var value_7 = director.ItemTableIndexedByDevice[arg1_3.id];
      var value_8 = director.ItemTableIndexedByDevice[value_7.roomId];
      if (typeof value_7 === "undefined" || typeof value_7.protocolId === "undefined") return Promise.resolve();
      var value_9 = value_6[value_7.protocolId];
      var value_10 = exports.parseVariable(arg1_3);
      var value_11 = {
        varName: value_10.varName,
        value: value_10.value,
        hidden: value_10.hidden
      };
      if (typeof value_9 == "undefined") {
        value_9 = {
          name: value_7.name,
          id: arg1_3.id,
          protocolId: value_7.protocolId,
          roomId: value_7.roomId,
          roomName: value_7.roomName,
          roomHidden: value_8.roomHidden,
          variables: []
        };
        value_9.variables.push(value_11);
        value_6[value_7.protocolId] = value_9;
      } else {
        value_9.variables.push(value_11);
      }
    }).then(function () {
      return Promise.resolve(value_6);
    });
  });
};
var navCache = require("./navigatorCache.js");
var variablesPassThroughCache = navCache.passThroughCache({
  cacheName: "variablesPassThroughCache"
});
exports.itemVariablesReq = function (req_2, res_2, arg3, arg4, arg5) {
  var value_12 = req_2.query.NOTIFYREMOVAL == undefined ? false : true;
  var value_13 = req_2.locals.fl || [];
  var q_2 = req_2.locals.q;
  if (value_13.length == 0) value_13 = ["id", "varName", "type", "hidden", "value", "variableId", "name", "roomName", "tileName", "tileIndex"];
  var ITEMQ_2 = req_2.query.ITEMQ;
  if (ITEMQ_2) ITEMQ_2 = rh.getQFromString(ITEMQ_2);
  if (typeof arg3 != "undefined") ITEMQ_2 = rh.combineQand(ITEMQ_2, arg3);
  if (req_2.query.VARNAMES) {
    var value_14 = req_2.query.VARNAMES.split(/,/);
    q_2 = rh.combineQand(q_2, {
      varName: {
        $in: value_14
      }
    });
  }
  if (typeof arg4 != "undefined") {
    ITEMQ_2 = rh.combineQand(ITEMQ_2, {
      id: Number(arg4)
    });
  }
  var value_15 = req_2.baseUrl + req_2.path + JSON.stringify(_.omit(req_2.query, ["SUBSCRIPTIONCLIENT", "JWT", "Q", "QUERY"])) + (JSON.stringify(req_2.locals.q) || "");
  var value_16;
  let value_17, value_18;
  var SUBSCRIPTIONCLIENT_2 = req_2.query.SUBSCRIPTIONCLIENT;
  if (SUBSCRIPTIONCLIENT_2) {
    variablesPassThroughCache.start({
      cacheKey: value_15,
      req: req_2,
      res: res_2,
      setupRouteListeners: function (arg1_4) {
        let items = [];
        var value_19 = _.throttle(function () {
          if (items.length > 0) {
            if (typeof arg5 === "function") items = arg5(items);
            var items_2 = items;
            items = [];
            arg1_4(items_2);
          }
        }, 250, {
          leading: true,
          trailing: true
        });
        var callback = function (arg1_5) {
          var value_21 = parseVariable(arg1_5);
          var value_22 = value_13.length > 0;
          if (value_22) items.push(_.pick(value_21, value_13)); else items.push(value_21);
          value_19();
        };
        let callback_2 = function (arg1_6) {
          if (value_17) {
            let varIndex_2 = arg1_6.varIndex;
            if (value_17[varIndex_2] === true) {
              callback(arg1_6);
            }
          }
        };
        let value_20 = _.throttle(function () {
          value_16 = exports.siftItemVariables(q_2, ITEMQ_2);
          value_16.then(function (arg1_7) {
            let value_23 = {};
            let value_24 = {};
            var items_3 = [];
            _.map(arg1_7, function (arg1_8) {
              let value_25 = arg1_8.id + ":" + arg1_8.variableId;
              if (typeof value_17[value_25] == "undefined") {
                items_3.push(value_25);
              }
              if (typeof value_24[arg1_8.id] == "undefined") {
                value_24[arg1_8.id] = [];
              }
              value_24[arg1_8.id].push(arg1_8.variableId);
              value_23[value_25] = true;
            });
            value_18 = value_24;
            value_17 = value_23;
            if (items_3.length != 0) {
              for (let value_26 of items_3) {
                callback(director.VariablesTableIndexed[value_26]);
              }
            }
          });
        }, 2000, {
          leading: false,
          trailing: true
        });
        let callback_3 = function () {
          value_20();
        };
        let callback_4 = function (arg1_9) {
          var value_27 = arg1_9.iddevice + ":" + arg1_9.idvariable;
          if (value_17[value_27]) {
            items.push({
              id: arg1_9.iddevice,
              variableId: arg1_9.idvariable,
              status: "Removed"
            });
            value_19();
          }
        };
        let callback_5 = function (arg1_10) {
          var iditem_2 = arg1_10.iditem;
          if (Array.isArray(value_18[iditem_2])) {
            for (let value_28 of value_18[iditem_2]) {
              items.push({
                id: iditem_2,
                variableId: value_28,
                status: "Removed"
              });
            }
            value_19();
          }
        };
        let callback_6 = function (arg1_11) {
          var value_29 = arg1_11.id + ":" + arg1_11.variableId;
          if (value_17[value_29]) callback(director.VariablesTableIndexed[value_29]);
        };
        let callback_7 = function (arg1_12) {
          if (value_18[arg1_12.iditem]) for (let value_31 of value_18[arg1_12.iditem]) {
            var value_30 = arg1_12.iditem + ":" + value_31;
            callback(director.VariablesTableIndexed[value_30]);
          }
        };
        value_16 = exports.siftItemVariables(q_2, ITEMQ_2);
        director.on("bVariableChanged", callback_2);
        director.on("bVariableAdded", callback_3);
        director.on("bVariableRenamed", callback_6);
        if (value_12) director.on("bVariableRemoved", callback_4);
        director.on("bOnItemAdded", callback_3);
        director.on("bItemRenamed", callback_7);
        if (value_12) director.on("OnItemRemoved", callback_5);
        return function () {
          if (callback_2) {
            director.removeListener("bVariableChanged", callback_2);
          }
          if (callback_3) {
            director.removeListener("bVariableAdded", callback_3);
            director.removeListener("bOnItemAdded", callback_3);
          }
          if (callback_4) {
            director.removeListener("bVariableRemoved", callback_4);
          }
          if (callback_6) {
            director.removeListener("bVariableRenamed", callback_6);
            director.removeListener("OnItemNameChanged", callback_6);
          }
          if (callback_7) {
            director.removeListener("bItemRenamed", callback_7);
          }
          if (callback_5) {
            director.removeListener("OnItemRemoved", callback_5);
          }
        };
      },
      initCallback: function (arg1_13) {
        value_16.then(function (arg1_14) {
          value_17 = {};
          value_18 = {};
          _.map(arg1_14, function (arg1_15) {
            if (!value_18[arg1_15.id]) {
              value_18[arg1_15.id] = [];
            }
            value_18[arg1_15.id].push(arg1_15.variableId);
            value_17[arg1_15.id + ":" + arg1_15.variableId] = true;
          });
          let items_4 = [];
          let items_5 = [];
          _.each(arg1_14, function (arg1_16) {
            items_4.push(parseVariable(arg1_16));
          });
          if (items_4.length > 0) {
            var value_32 = value_13.length > 0;
            _.each(items_4, function (arg1_17, arg2) {
              if (value_32) items_5.push(_.pick(arg1_17, value_13)); else items_5.push(arg1_17);
            });
          }
          if (typeof arg5 === "function") items_5 = arg5(items_5);
          arg1_13(items_5);
        });
      }
    });
  } else {
    value_16 = exports.siftItemVariables(q_2, ITEMQ_2);
    return value_16.then(function (arg1_18) {
      var items_6 = [];
      _.each(arg1_18, function (arg1_19) {
        items_6.push(parseVariable(arg1_19));
      });
      var value_33 = rh.filterItems(items_6, value_13);
      if (typeof arg5 === "function") value_33 = arg5(value_33);
      if (value_33.length > 0) res_2.send(value_33); else res_2.send([]);
    });
  }
};
exports.tileAggregateReq = function (req_3, res_3, arg3_2, arg4_2, middlewareArg) {
  var tiles_2 = req_3.body.tiles;
  var value_34 = {};
  var value_35 = {};
  var value_36 = {};
  var items_7 = [];
  function helper(arg1_20, arg2_2) {
    var value_37;
    if (!arg1_20.deviceid) return;
    if (typeof arg1_20.varIndex == "undefined") {
      value_37 = arg1_20.deviceid + ":" + arg1_20.variableid;
      arg1_20.varIndex = value_37;
    } else {
      value_37 = arg1_20.varIndex;
    }
    arg1_20 = parseVariable(arg1_20);
    _.each(value_34[value_37], function (tileIndexArg) {
      var arg1_20_2 = arg1_20;
      if (tileIndexArg > 0) arg1_20_2 = _.clone(arg1_20);
      var value_38 = tiles_2[tileIndexArg];
      arg1_20_2.tileIndex = tileIndexArg;
      arg1_20_2.tileName = value_38.name;
      if (typeof value_38.aggregate != "undefined") {
        value_38.data[value_37] = arg1_20;
        if (value_38.aggregate.groupBy) {
          var groups_2 = value_38.aggregate.groups;
          var value_39 = arg1_20[value_38.aggregate.groupBy];
          if (typeof groups_2[value_39] == "undefined") groups_2[value_39] = {
            name: value_39
          };
        }
      } else {
        var value_40 = rh.filterItem(arg1_20_2, value_38.fields);
        if (Object.keys(value_40).length > 0) arg2_2.push(value_40);
      }
    });
  }
  function helper_2(arg1_21, arg2_3, arg3_3) {
    var value_41;
    if (!arg2_3.iddevice) {
      return;
    }
    value_41 = arg2_3.iddevice;
    _.each(arg1_21[value_41], function (tileIndexArg_2) {
      var arg2_3_2 = arg2_3;
      if (tileIndexArg_2 > 0) arg2_3_2 = _.clone(arg2_3);
      var value_42 = tiles_2[tileIndexArg_2];
      arg2_3_2.tileIndex = tileIndexArg_2;
      arg2_3_2.tileName = value_42.name;
      var value_43 = rh.filterItem(arg2_3_2, value_42.fields);
      if (Object.keys(value_43).length > 0) arg3_3.push(value_43);
    });
  }
  function helper_3(arg1_22) {
    _.each(tiles_2, function (arg1_23, arg2_4) {
      var aggregate_2 = arg1_23.aggregate;
      if (typeof aggregate_2 == "object") {
        var groups_3 = arg1_23.aggregate.groups;
        var keys_2 = Object.keys(groups_3);
        _.each(groups_3, function (arg1_24) {
          if (aggregate_2.op == "count") {
            arg1_24.newValue = 0;
            arg1_24.newTotal = 0;
            if (aggregate_2.where && aggregate_2.where.comparison && aggregate_2.where.field) {
              _.each(arg1_23.data, function (arg1_25) {
                var value_45 = true;
                if (aggregate_2.groupBy != "ALL" && arg1_25[aggregate_2.groupBy] != arg1_24.name) value_45 = false;
                if (value_45) {
                  if (aggregate_2.where.comparison == ">" && arg1_25[aggregate_2.where.field] > aggregate_2.where.compareTo) arg1_24.newValue++; else if (aggregate_2.where.comparison == "<" && arg1_25[aggregate_2.where.field] < aggregate_2.where.compareTo) arg1_24.newValue++; else if (aggregate_2.where.comparison == "=" && arg1_25[aggregate_2.where.field] == aggregate_2.where.compareTo) arg1_24.newValue++; else if (aggregate_2.where.comparison == "!=" && arg1_25[aggregate_2.where.field] != aggregate_2.where.compareTo) arg1_24.newValue++; else if (aggregate_2.where.comparison == ">=" && arg1_25[aggregate_2.where.field] >= aggregate_2.where.compareTo) arg1_24.newValue++; else if (aggregate_2.where.comparison == "<=" && arg1_25[aggregate_2.where.field] <= aggregate_2.where.compareTo) arg1_24.newValue++;
                  if (aggregate_2.where.comparison == "between" && arg1_25[aggregate_2.where.field] > aggregate_2.where.compareMin && arg1_25[aggregate_2.where.field] < aggregate_2.where.compareMax) arg1_24.newValue++;
                  arg1_24.newTotal++;
                }
              });
            }
            var value_44;
            if (aggregate_2.where.comparison != "between") value_44 = "Count item query " + JSON.stringify(arg1_23.q) + " and variable query " + JSON.stringify(arg1_23.v) + " where " + aggregate_2.where.field + " " + aggregate_2.where.comparison + " " + aggregate_2.where.compareTo; else value_44 = "Count item query " + JSON.stringify(arg1_23.q) + " and variable query " + JSON.stringify(arg1_23.v) + " where " + aggregate_2.where.field + " " + aggregate_2.where.comparison + " " + aggregate_2.where.compareMin + " and " + aggregate_2.where.compareMax;
            if (arg1_24.newValue != arg1_24.oldValue || arg1_24.oldTotal != arg1_24.newTotal) {
              arg1_24.dts = {
                friendlyName: value_44,
                count: arg1_24.newValue,
                total: arg1_24.newTotal,
                tileName: arg1_23.name,
                tileIndex: arg2_4
              };
              if (keys_2.length > 1) arg1_24.dts.groupName = arg1_24.name;
            } else {
              arg1_24.dts = null;
            }
            arg1_24.oldValue = arg1_24.newValue;
            arg1_24.oldTotal = arg1_24.newTotal;
          }
        });
        _.each(groups_3, function (arg1_26) {
          var value_46 = rh.filterItem(arg1_26.dts, arg1_23.fields);
          if (Object.keys(value_46).length > 0) arg1_22.push(value_46);
        });
      }
    });
  }
  function helper_4(arg1_27) {}
  function helper_5(arg1_28, arg2_5) {
    if (arg1_28.q) arg1_28.q = rh.parseQForRegexp(arg1_28.q);
    if (arg1_28.v) arg1_28.v = rh.parseQForRegexp(arg1_28.v);
    var value_47 = "Variables";
    if (arg1_28.kind == "DataToUI") value_47 = "DataToUI"; else if (arg1_28.kind == "DataToUIRaw") value_47 = "DataToUIRaw"; else if (arg1_28.kind == "Variables") value_47 = "Variables";
    if (typeof arg1_28.aggregate != "undefined") {
      if (typeof arg1_28.data == "undefined") arg1_28.data = {};
      if (typeof arg1_28.aggregate.groupBy == "undefined") arg1_28.aggregate.groupBy = "ALL";
      if (typeof arg1_28.aggregate.groups == "undefined") arg1_28.aggregate.groups = {};
    }
    return exports.siftItems(arg1_28.q).then(function (arg1_29) {
      if (value_47 == "DataToUI") {
        let value_49 = arg1_29[value_48];
        if (typeof value_35[value_49] == "undefined") {
          value_35[value_49] = [];
        }
        value_35[value_49].push(arg2_5);
      }
      if (value_47 == "DataToUIRaw") {
        for (var value_48 = 0; value_48 < arg1_29.length; value_48++) {
          let value_50 = arg1_29[value_48];
          if (typeof value_36[value_50] == "undefined") {
            value_36[value_50] = [];
          }
          value_36[value_50].push(arg2_5);
        }
        return Promise.resolve();
      } else {
        if (value_47 == "Variables") {
          return exports.siftVariables(arg1_29, arg1_28.v).then(function (arg1_30) {
            _.map(arg1_30, function (arg1_31) {
              var value_51 = arg1_31.deviceid + ":" + arg1_31.variableid;
              if (typeof value_34[value_51] == "undefined") {
                value_34[value_51] = [];
                items_7.push(arg1_31);
              }
              value_34[value_51].push(arg2_5);
            });
          });
        }
      }
    });
  }
  function helper_6() {
    value_34 = {};
    items_7 = [];
    return Promise.each(tiles_2, function (arg1_32, arg2_6) {
      return helper_5(arg1_32, arg2_6);
    });
  }
  function helper_7(arg1_33) {
    var items_8 = [];
    _.each(items_7, function (arg1_34) {
      helper(arg1_34, items_8);
    });
    helper_3(items_8);
    if (items_8.length > 0) arg1_33.emitToClient(items_8);
  }
  helper_6().then(function () {
    var value_52 = null;
    var SubscriptionClient_2 = req_3.body.SubscriptionClient;
    var items_9 = [];
    var value_53 = _.throttle(function () {
      if (items_9.length > 0) {
        var items_9_2 = items_9;
        items_9 = [];
        value_52.emitToClient(items_9_2);
      }
    }, 200, {
      leading: true,
      trailing: true
    });
    var value_54 = _.throttle(function (arg1_35) {
      helper_3(arg1_35);
      if (arg1_35.length > 0) {
        items_9 = items_9.concat(arg1_35);
        value_53();
      }
    }, 500, {
      leading: false,
      trailing: true
    });
    if (SubscriptionClient_2) {
      value_52 = ev.addSubscription({
        route: req_3.baseUrl + req_3.path,
        url: req_3.originalUrl
      });
      var value_55 = value_52.initSubscriptionFromURL(req_3.originalUrl + JSON.stringify(tiles_2));
      value_52.addEvent({
        kind: "VariablesChanged",
        idVarMap: value_34
      });
      value_52.addEvent({
        kind: "OnDataToUI",
        idDevMap: value_35
      });
      value_52.addEvent({
        kind: "OnDataToUIRaw",
        idDevMap: value_36
      });
      value_52.addEvent({
        OnSystemEvent: "OnVariableAdded"
      });
      value_52.addEvent({
        OnSystemEvent: "OnVariableRemoved"
      });
      value_52.on("OnSystemEvent", function (arg1_36) {
        logger.info("Variable added/removed; restarting client variable subscriptions.");
      });
      value_52.on("OnDataToUI", function (arg1_37) {
        var items_11 = [];
        helper_2(value_35, arg1_37, items_11);
        items_9 = items_9.concat(arg1_37);
        value_53();
      });
      value_52.on("OnDataToUIRaw", function (arg1_38) {
        var items_12 = [];
        helper_2(value_36, arg1_38, items_12);
        items_9 = items_9.concat(arg1_38);
        value_53();
      });
      value_52.on("VariablesChanged", function (arg1_39) {
        var items_13 = [];
        helper(arg1_39, items_13);
        value_54(items_13);
        if (items_13.length > 0) {
          items_9 = items_9.concat(items_13);
          value_53();
        }
      });
      value_52.on("end", function () {});
      value_52.on("message", function (arg1_40) {
        if (arg1_40.command && arg1_40.command == "addTile") {
          console.log("Adding tile: ", JSON.stringify(arg1_40.tile));
        }
        if (arg1_40.command && arg1_40.command == "removeTile") {
          console.log("Removing tile: ", JSON.stringify(arg1_40.tileName));
        }
      });
      value_52.on("start", function () {
        helper_7(value_52);
      });
      if (middlewareArg) {
        value_52.middleware = middlewareArg;
      }
      value_52.init(SubscriptionClient_2);
      res_3.send({
        subscriptionId: value_55
      });
    } else {
      var items_10 = [];
      _.each(items_7, function (arg1_41) {
        var items_14 = [];
        _.each(items_7, function (arg1_42) {
          helper(arg1_42, items_14);
        });
        helper_3(items_14);
      });
      if (items_10.length > 0) res_3.send(items_10); else res_3.send([]);
    }
  });
};
