// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var _ = require("lodash");
var Promise = require("bluebird");
var rh = require("./routeHelper.js");
var sift = require("sift");
var fs = require("fs");
var queueAndThrottle = require("./queueAndThrottle.js");
var async = require("async");
const stats = require("./stats");
var director;
var logger;
var status;
var ev;
var getCodeItemCache;
exports.init = function (arg1, arg2) {
  director = require("./director");
  logger = require("./logger");
  ev = require("./eventSubscriptions");
  status = require("./status");
  config = require("./config");
  setupProgrammingCache();
};
exports.Conditional = function (arg1_2, arg2_2, arg3, arg4, owneridtypeArg, owneriditemArg) {
  this.cond = {};
  this.addParam = function (arg1_3, arg2_3, arg3_2, arg4_2, arg5, arg6) {
    if (arg4_2) {
      if (!arg5) arg5 = "value";
      if (!arg6) arg6 = "{display}";
    }
    this.cond.params.push({
      name: arg1_3,
      type: arg2_3,
      valueType: arg3_2,
      values: arg4_2,
      valueField: arg5,
      valueDisplay: arg6
    });
    return this;
  };
  this.addDynamicParam = function (arg1_4, arg2_4, arg3_3, arg4_3) {
    this.cond.params.push({
      name: arg1_4,
      type: arg2_4,
      valueType: arg3_3,
      valueSrc: arg4_3.valueSrc,
      valueField: arg4_3.valueField,
      valueDisplay: arg4_3.valueDisplay
    });
    return this;
  };
  this.addParamTrueFalse = function (arg1_5) {
    this.cond.params.push({
      name: arg1_5,
      type: "LIST",
      valueType: "STRING",
      valueField: "value",
      valueDisplay: "{display}",
      values: [{
        display: "True",
        value: "TRUE"
      }, {
        display: "False",
        value: "FALSE"
      }]
    });
    return this;
  };
  this.addComparisonConditional = function () {
    this.cond.params.push({
      name: "__CONDITIONAL",
      type: "LIST",
      valueType: "STRING",
      valueField: "value",
      valueDisplay: "{display}",
      values: [{
        display: "=",
        value: "EQUAL"
      }, {
        display: ">",
        value: "GREATER_THAN"
      }, {
        display: "<",
        value: "LESS_THAN"
      }, {
        display: ">=",
        value: "GREATER_THAN_OR_EQUAL"
      }, {
        display: "<=",
        value: "LESS_THAN_OR_EQUAL"
      }, {
        display: "!=",
        value: "NOT_EQUAL"
      }]
    });
    return this;
  };
  this.addComparisonConditionalSansEqual = function () {
    this.cond.params.push({
      name: "__CONDITIONAL",
      type: "LIST",
      valueType: "STRING",
      valueField: "value",
      valueDisplay: "{display}",
      values: [{
        display: ">",
        value: "GREATER_THAN"
      }, {
        display: "<",
        value: "LESS_THAN"
      }, {
        display: ">=",
        value: "GREATER_THAN_OR_EQUAL"
      }, {
        display: "<=",
        value: "LESS_THAN_OR_EQUAL"
      }, {
        display: "!=",
        value: "NOT_EQUAL"
      }]
    });
    return this;
  };
  this.addEqualityConditional = function () {
    this.cond.params.push({
      name: "__CONDITIONAL",
      type: "LIST",
      valueType: "STRING",
      valueField: "value",
      valueDisplay: "{display}",
      values: [{
        display: "=",
        value: "EQUAL"
      }, {
        display: "!=",
        value: "NOT_EQUAL"
      }]
    });
    return this;
  };
  this.addVariableEqualityConditional = function () {
    this.cond.params.push({
      name: "__VARIABLECONDITIONAL",
      type: "LIST",
      valueType: "STRING",
      valueField: "value",
      valueDisplay: "{display}",
      values: [{
        display: "EQUAL",
        value: "="
      }, {
        display: "NOT EQUAL",
        value: "!="
      }]
    });
    return this;
  };
  this.addParam_IS_ISNOT = function (arg1_6) {
    this.cond.params.push({
      name: arg1_6,
      type: "LIST",
      valueType: "STRING",
      valueField: "value",
      valueDisplay: "{display}",
      values: [{
        display: "is",
        value: "IS"
      }, {
        display: "is not",
        value: "IS NOT"
      }]
    });
    return this;
  };
  this.addParamRanged = function (arg1_7, arg2_5, arg3_4, arg4_4, arg5_2) {
    if (!this.cond.params) this.cond.params = [];
    if (!arg5_2) arg5_2 = 1;
    this.cond.params.push({
      name: arg1_7,
      type: "RANGED_" + arg4_4,
      low: arg2_5,
      high: arg3_4,
      valueType: arg4_4,
      resolution: arg5_2
    });
    return this;
  };
  this.toJSON = function () {
    var cond_2 = this.cond;
    if (cond_2.params.length == 0) delete cond_2.params;
    this.cond = null;
    return cond_2;
  };
  this.cond = {
    label: arg1_2,
    display: arg2_2,
    type: arg4,
    name: arg3,
    params: []
  };
  if (owneridtypeArg) this.cond.owneridtype = owneridtypeArg;
  if (owneriditemArg) this.cond.owneriditem = owneriditemArg;
};
function addTemplate(arg1_8) {
  return (arg1_8.replace(/\s/g, "").match(/[+\-]?([0-9\.]+)/g) || []).reduce(function (arg1_9, arg2_6) {
    return parseFloat(arg1_9) + parseFloat(arg2_6);
  });
}
function cloneAndUntemplateParamEvent(arg1_10, eventIdArg) {
  var value_2 = _.clone(arg1_10, true);
  var value_3 = value_2.display.match(/PARAM:(\d+)/);
  var value_4 = director.ItemTableIndexedByDevice[value_2.deviceId];
  if (Array.isArray(value_3)) {
    value_2.eventId = eventIdArg;
    value_2.proxy = value_4.proxy;
    delete value_2.selector;
    if (Array.isArray(value_2.params[0].values)) {
      var value_5 = sift({
        eventId: eventIdArg
      }, value_2.params[0].values);
      if (value_5.length > 0) {
        value_2.display = value_2.display.replace("PARAM:" + value_3[1].toString(), value_5[0].name);
        value_2.eventId = eventIdArg;
        delete value_2.params;
        return value_2;
      }
    } else if (value_2.params && value_2.params[0] && value_2.params[0].low) {
      var evLow_2 = value_2.params[0].evLow;
      var evHigh_2 = value_2.params[0].evHigh;
      if (evLow_2 <= eventIdArg && evHigh_2 >= eventIdArg && value_2.templateFromEventId) {
        var value_6 = value_2.templateFromEventId.format(eventIdArg);
        try {
          value_6 = addTemplate(value_6);
          value_2.display = value_2.display.replace("PARAM:" + value_3[1].toString(), value_6);
        } catch (error_2) {}
        delete value_2.params;
        delete value_2.templateFromEventId;
        delete value_2.templateToEventId;
        return value_2;
      }
    }
  }
}
function cleanParamEvt(req) {
  if (req.params && req.params[0]) {
    delete req.params[0].evLow;
    delete req.params[0].evHigh;
  }
  if (req.templateFromEventId) delete req.templateFromEventId;
  if (req.templateToEventId) delete req.templateToEventId;
  return req;
}
var genFirstProxyCache = function () {
  var value_7 = {};
  for (var value_8 = 0; value_8 < director.ItemTable.length; value_8++) {
    var value_9 = director.ItemTable[value_8];
    if (value_9.proxyOrder == 1) {
      value_7[value_9.protocolId] = value_9.name;
    }
  }
  firstProxyNameByProtocolId = value_7;
};
exports.enhanceEventMetaData = function (arg1_11, arg2_7, arg3_5, arg4_5, arg5_3) {
  if (!firstProxyNameByProtocolId) genFirstProxyCache();
  function helper(arg1_12) {
    var callback = function (arg1_13) {
      var value_10 = _.clone(arg1_13);
      if (typeof value_10 == "undefined") {
        console.log("undefined.  weird.");
        return;
      }
      var value_11 = director.ItemTableIndexedByDevice[value_10.deviceId];
      var name_2 = value_11.name;
      if (value_11.id == value_11.protocolId && value_11.protocolId) {
        name_2 = firstProxyNameByProtocolId[value_11.protocolId];
      }
      value_10.deviceName = name_2;
      value_10.deviceRoomName = value_11.roomName;
      if (arg3_5) {}
      return exports.getCodeItems(value_10.deviceId, value_10.eventId, arg4_5, arg5_3).then(function (arg1_14) {
        if (arg1_14) {
          value_10.enabled = arg1_14.enabled;
          if (arg1_14.codeItems) {
            if (value_10.display) {
              value_10.display = value_10.display.replace(/NAME/, itemToString(value_11));
              value_10.display = processEventDescription(value_10.display);
            }
            value_10.codeItems = arg1_14.codeItems;
          }
        } else {
          value_10.enabled = true;
        }
        if (typeof arg2_7 == "undefined" && arg3_5) return value_10; else if (!arg3_5 && value_10.codeItems) return value_10; else if (arg2_7 == value_10.eventId) return value_10; else return null;
      });
    };
    return Promise.mapSeries(arg1_12, function (arg1_15) {
      return callback(arg1_15).then(function (arg1_16) {
        if (arg1_16 && arg1_16.boundEvents && arg1_16.boundEvents.length > 0) return Promise.mapSeries(arg1_16.boundEvents, function (arg1_17) {
          return callback(arg1_17);
        }).then(function (boundEventsArg) {
          arg1_16.boundEvents = boundEventsArg;
          return arg1_16;
        }); else return arg1_16;
      });
    }).then(_.compact).then(function (arg1_18) {
      return arg1_18;
    });
  }
  return Promise.resolve().then(function () {
    if (typeof arg2_7 != "undefined") {
      for (var value_12 = 0; value_12 < arg1_11.length; value_12++) {
        var value_13 = arg1_11[value_12];
        value_13 = exports.unTemplateEvent(value_13.deviceId, value_13, arg2_7);
        if (value_13.eventId == arg2_7) {
          return [value_13];
        } else if (value_13.params) {
          var value_14 = value_13.params[0];
          if (value_14.type == "RANGE" && value_14.evLow <= arg2_7 && value_14.evHigh >= arg2_7) {
            let value_15 = cloneAndUntemplateParamEvent(value_13, arg2_7);
            if (value_15) return [value_15];
          }
          if (value_14.type == "LIST") {
            let value_16 = cloneAndUntemplateParamEvent(value_13, arg2_7);
            if (value_16) return [value_16];
          }
        }
      }
    }
    return arg1_11;
  }).then(helper).then(function (arg1_19) {
    return Promise.mapSeries(arg1_19, function (req_2) {
      req_2 = exports.unTemplateEvent(req_2.deviceId, req_2, req_2.eventId);
      if (!req_2.params) {
        return req_2;
      }
      if (req_2.params) {
        var value_17 = req_2.params[0];
        var deviceId_2 = req_2.deviceId;
        var items = [];
        var value_18 = arg4_5.codeItemCache[deviceId_2] || [];
        var items_2 = [];
        for (var value_19 = 0; value_19 < value_18.length; value_19++) {
          var value_20 = value_18[value_19];
          if (value_17.type == "RANGE") {
            if (value_20.eventid >= value_17.evLow && value_20.eventid <= value_17.evHigh) {
              let value_21 = cloneAndUntemplateParamEvent(req_2, value_20.eventid);
              if (value_21) {
                items.push(value_21);
                items_2.push(value_21);
              }
            }
          }
          if (value_17.type == "LIST") {
            let value_22 = cloneAndUntemplateParamEvent(req_2, value_20.eventid);
            if (value_22) {
              items.push(value_22);
              items_2.push(value_22);
            }
          }
        }
        if (arg3_5) {
          req_2.boundEvents = items_2;
          return helper(items_2).then(function (arg1_20) {
            return req_2;
          });
        } else {
          return helper(items).then(function (arg1_21) {
            return arg1_21;
          });
        }
      }
    }).then(function (arg1_22) {
      return arg1_22;
    });
  }).then(_.flatten).then(function (arg1_23) {
    return arg1_23;
  });
};
exports.getCodeItems = function (arg1_24, arg2_8, arg3_6, arg4_6) {
  var value_23 = _.clone(arg3_6.codeItemCacheHash[arg1_24 + ":" + arg2_8], true);
  if (!value_23) return Promise.resolve();
  return traverseCodeItem(value_23, arg4_6).then(function () {
    return value_23.codeItems[0];
  });
};
function traverseCodeItem(arg1_25, arg2_9) {
  var items_3 = [];
  if (typeof arg1_25 == "undefined") return Promise.resolve();
  if (Array.isArray(arg1_25)) {
    return Promise.mapSeries(arg1_25, function (arg1_26) {
      return traverseCodeItem(arg1_26, arg2_9);
    });
  }
  if (arg1_25.codeItems) {
    items_3.push(traverseCodeItem(arg1_25.codeItems, arg2_9));
  }
  if (arg1_25.hasOwnProperty("display")) {
    var value_24 = director.ItemTableIndexedByDevice[Number(arg1_25.deviceId)];
    if (value_24) {
      arg1_25.display = processEventDescription(arg1_25.display);
      arg1_25.display = arg1_25.display.replace(/NAME/, itemToString(value_24));
      var commandCacheFilename = exports.getCommandCacheFilename(value_24);
      var value_25 = arg2_9.jsItems[commandCacheFilename];
      if (value_25 && value_25.filterCodeItem) {
        items_3.push(value_25.filterCodeItem(arg1_25, value_24.id).then(function (arg1_25Arg) {
          arg1_25 = arg1_25Arg;
        }));
      }
    }
  }
  return Promise.all(items_3);
}
function cleanCodeItems(req_3) {
  if (req_3 === undefined) return;
  if (req_3.hasOwnProperty("id")) {
    req_3.codeItemId = req_3.id;
    delete req_3.id;
  }
  if (req_3.hasOwnProperty("device")) {
    req_3.deviceid = req_3.device;
    delete req_3.device;
  }
  if (Array.isArray(req_3)) {
    for (let value_27 = 0; value_27 < req_3.length; value_27++) {
      let value_28 = req_3[value_27];
      cleanCodeItems(value_28);
    }
  }
  if (req_3.codeitems) {
    req_3.codeItems = req_3.codeitems.codeitem;
    delete req_3.codeitems;
  }
  if (req_3.codeitem) {
    req_3.codeItems = req_3.codeitem;
    delete req_3.codeitem;
  }
  if (req_3.codeItems) {
    cleanCodeItems(req_3.codeItems);
  }
  if (req_3.codeItem) {
    cleanCodeItems(req_3.codeItem);
  }
  if (req_3.commandconditional) {
    req_3.cmdcond = req_3.commandconditional;
    delete req_3.commandconditional;
  }
  if (req_3.cmdcond) {
    if (req_3.cmdcond.deviceconditional) {
      req_3.conditional = req_3.cmdcond.deviceconditional;
      cleanCodeItems(req_3.conditional);
    } else if (req_3.cmdcond.devicecommand) {
      req_3.command = req_3.cmdcond.devicecommand;
      cleanCodeItems(req_3.command);
    }
    delete req_3.cmdcond;
  }
  var value_26 = req_3.hasOwnProperty("display");
  if (req_3.subitems) {
    req_3.codeItems = req_3.subitems.codeitem;
    delete req_3.subitems;
    cleanCodeItems(req_3.codeItems);
  }
  if (value_26) {
    let value_29 = director.ItemTableIndexedByDevice[Number(req_3.deviceid)];
    if (value_29) {
      req_3.deviceName = value_29.name;
      req_3.deviceRoomName = value_29.roomName;
    }
    req_3.deviceId = req_3.deviceid;
    delete req_3.deviceid;
    req_3.creatorState = req_3.creatorstate;
    delete req_3.creatorstate;
  }
  if (req_3.params == "") req_3.params = [];
  if (req_3.params) {
    let items_4 = [];
    let param_2 = req_3.params.param;
    for (let value_30 in param_2) {
      let value_31 = param_2[value_30];
      items_4.push({
        name: value_31.name,
        value: value_31.value.static,
        type: value_31.value.type
      });
    }
    req_3.params = items_4;
  }
  if (req_3.param) {
    let items_5 = [];
    let param_3 = req_3.param;
    for (let value_32 in param_3) {
      let value_33 = param_3[value_32];
      items_5.push({
        name: value_33.name,
        value: value_33.$t,
        type: value_33.type
      });
    }
    req_3.params = items_5;
    delete req_3.param;
  }
  return;
}
exports.mergeXMLConditionals = function (arg1_27, arg2_10) {
  var value_34 = director.ItemTableIndexedByDevice[arg1_27];
  if (!value_34) return Promise.resolve(arg2_10);
  var value_35;
  if (value_34.conditionals && value_34.conditionals.conditional) value_35 = value_34.conditionals.conditional;
  if (typeof value_35 == "undefined") value_35 = []; else if (!Array.isArray(value_35)) value_35 = [value_35];
  if (value_35.length > 0) {
    var value_36 = {};
    _.each(value_35, function (arg1_28, arg2_11) {
      value_36[arg1_28.id] = arg1_28;
    });
    _.each(arg2_10, function (arg1_29) {
      var description_2 = (value_36[arg1_29.label] || ({})).description;
      delete arg1_29.label;
      if (description_2) arg1_29.display = "If " + description_2;
    });
  }
  return Promise.resolve(arg2_10);
};
exports.mergeXMLEvents = function (arg1_30, arg2_12) {
  var value_37 = director.ItemTableIndexedByDevice[arg1_30];
  if (!value_37) return Promise.resolve(arg2_12);
  var value_38 = value_37.events || [];
  if (!Array.isArray(value_38)) value_38 = [value_38];
  if (value_38.length > 0) {
    var value_39 = {};
    _.each(value_38, function (arg1_31, arg2_13) {
      value_39[arg1_31.id] = arg1_31;
    });
    _.each(arg2_12, function (arg1_32) {
      var description_3 = (value_39[arg1_32.eventId] || ({})).description;
      if (description_3) arg1_32.display = description_3;
    });
  }
  return Promise.resolve(arg2_12);
};
exports.getProperties = function (arg1_33) {
  return director.sendDeviceCommandPromise(arg1_33, "GET_PROPERTIES", {}).then(function (arg1_34) {
    var value_40 = rh.trimResponseXMLArray(arg1_34, "State");
    return value_40;
  });
};
exports.mergeXMLCommands = function (arg1_35, arg2_14, arg3_7) {
  var value_41 = director.ItemTableIndexedByDevice[arg1_35];
  if (!value_41) return Promise.resolve(arg2_14);
  var value_42;
  if (value_41.commands && value_41.commands.command) value_42 = value_41.commands.command;
  if (typeof value_42 == "undefined") value_42 = []; else if (!Array.isArray(value_42)) value_42 = [value_42];
  if (value_42.length > 0) {
    var value_43 = {};
    _.each(value_42, function (arg1_36, arg2_15) {
      value_43[arg1_36.id] = arg1_36;
    });
    _.each(arg2_14, function (arg1_37) {
      var description_4 = (value_43[arg1_37.id] || ({})).description;
      if (description_4) {
        arg1_37.display = description_4;
      }
      delete arg1_37.id;
    });
  }
  return Promise.resolve(arg2_14);
};
var getItemCommands = exports.getItemCommands = function (arg1_38, arg2_16, arg3_8, arg4_7) {
  var value_44 = director.ItemTableIndexedByDevice[arg1_38];
  var items_6 = [];
  items_6.push(sift({
    deviceId: {
      $in: [value_44.id, value_44.protocolId]
    }
  }, arg4_7.ProgrammingCache.commands));
  return Promise.all(items_6).then(function (arg1_39) {
    var items_7 = [];
    _.each(arg1_39, function (arg1_40) {
      items_7 = items_7.concat(arg1_40);
    });
    return _.compact(items_7);
  }).map(function (req_4) {
    if (arg2_16) {
      if (req_4.command == arg2_16) {
        var value_45 = 0;
        if (!req_4.params) req_4.params = [];
        for (var value_46 = 0; value_46 < req_4.params.length; value_46++) {
          var name_3 = req_4.params[value_46].name;
          if (arg3_8.indexOf(name_3) != -1) value_45++;
        }
        if (value_45 == req_4.params.length) return req_4;
      }
    } else return req_4;
  }).then(_.compact);
};
function getItemLoopsOrConditionals(arg1_41, arg2_17, arg3_9, arg4_8, arg5_4) {
  var value_47 = director.ItemTableIndexedByDevice[arg2_17];
  var value_48 = sift({
    deviceId: {
      $in: [value_47.id, value_47.protocolId]
    }
  }, arg5_4.ProgrammingCache[arg1_41]);
  return Promise.all(value_48).then(function (arg1_42) {
    var items_8 = [];
    _.each(arg1_42, function (arg1_43) {
      items_8 = items_8.concat(arg1_43);
    });
    return _.compact(items_8);
  }).map(function (req_5) {
    req_5.deviceId = value_47.id;
    if (arg3_9) {
      if (req_5.name == arg3_9) {
        var value_49 = 0;
        if (!req_5.params) req_5.params = [];
        for (var value_50 = 0; value_50 < req_5.params.length; value_50++) {
          var name_4 = req_5.params[value_50].name;
          if (arg4_8.indexOf(name_4) != -1) value_49++;
        }
        if (value_49 == req_5.params.length) return req_5;
      }
    } else return req_5;
  }).then(_.compact);
}
var getItemConditionals = exports.getItemConditionals = function (arg1_44, arg2_18, arg3_10, arg4_9) {
  return getItemLoopsOrConditionals("conditionals", arg1_44, arg2_18, arg3_10, arg4_9);
};
var getItemLoops = exports.getItemLoops = function (arg1_45, arg2_19, arg3_11, arg4_10) {
  return getItemLoopsOrConditionals("loops", arg1_45, arg2_19, arg3_11, arg4_10);
};
exports.customSelectDataReq = function (req_6, res_2) {
  var COMMAND_2 = req_6.query.COMMAND;
  var value_51 = "";
  try {
    value_51 = JSON.parse(req_6.query.VALUE);
  } catch (error_3) {
    value_51 = req_6.query.VALUE;
  }
  var SEARCH_2 = req_6.query.SEARCH;
  var FILTER_2 = req_6.query.FILTER;
  var value_52 = true;
  if (req_6.query.hasOwnProperty("PARSEXML")) {
    value_52 = rh.stringToBoolean(req_6.query.PARSEXML);
  }
  if (!COMMAND_2) {
    res_2.status(400).send({
      error: "No command specified"
    });
    return;
  }
  var value_53 = {};
  value_53.Function = COMMAND_2;
  value_53.Value = value_51;
  value_53.Search = SEARCH_2;
  value_53.SearchFilter = FILTER_2;
  var Promise_2 = new Promise(function (resolve_2, reject) {
    director.sendDeviceCommand(req_6.locals.deviceId, "GET_CUSTOM_SELECT_DATA", value_53, function (arg1_46, arg2_20) {
      var value_55 = rh.trimResponseXMLArray(arg2_20, "SEQ");
      resolve_2(value_55);
    });
  });
  var value_54 = director.onDataToUIWithTimeout(req_6.locals.deviceId, function (arg1_47) {
    if (arg1_47.iddevice == req_6.locals.deviceId) {
      var derefValue = rh.getDerefValue("data.devicecommand.params.param", arg1_47);
      var value_56 = sift({
        name: "SEQ"
      }, derefValue)[0];
      if (typeof value_56 == "undefined") return;
      Promise.join(Promise_2).then(function (arg1_48) {
        if (value_56.value.static == arg1_48[0]) {
          var value_57 = sift({
            name: "DATA"
          }, derefValue)[0];
          if (value_57) {
            value_54({
              clear: true,
              removeListener: true
            });
            if (value_52) {
              var value_58 = rh.parseXMLinJSON(JSON.parse(JSON.stringify(value_57.value)));
              res_2.send(value_58.static);
            } else {
              res_2.header({
                "content-type": "text/xml"
              });
              res_2.send(value_57.value.static);
            }
          }
        }
      });
    }
  }, function (arg1_49) {
    value_54({
      clear: true,
      removeListener: true
    });
    res_2.status(400).send({
      error: "timeout"
    });
  }, 10000);
};
exports.getItemCommandsReq = function (req_7, res_3, arg3_12) {
  var q_2 = req_7.locals.q;
  var value_59 = req_7.locals.fl || [];
  var optionalParam = rh.getOptionalParam(req_7.query, "TAG", "string");
  if (optionalParam) q_2 = rh.combineQand(q_2, {
    "codeitems.creatorstate": new RegExp(optionalParam)
  });
  var value_60;
  var projItem_2 = req_7.locals.projItem;
  if (req_7.locals.deviceId) {
    if (projItem_2.protocolId && projItem_2.parentId == projItem_2.protocolId) {
      value_60 = [projItem_2.id, projItem_2.parentId];
    } else value_60 = [req_7.locals.deviceId];
  } else {
    if (arg3_12) value_60 = _.map(sift(arg3_12, director.ItemTable), "id"); else value_60 = _.map(director.ItemTable, "id");
  }
  exports.getCommandCache().then(function (arg1_50) {
    var value_61 = sift({
      deviceId: {
        $in: value_60
      }
    }, arg1_50.ProgrammingCache.commands);
    return Promise.map(value_61, function (arg1_51) {
      return exports.unTemplateEvent(arg1_51.deviceId, _.clone(arg1_51));
    }).then(function (arg1_52) {
      if (q_2) arg1_52 = rh.loadQ(q_2, arg1_52);
      arg1_52 = rh.filterItems(arg1_52, value_59, false);
      res_3.send(arg1_52);
    });
  }).catch(function (error_4) {
    res_3.status(400).send({
      error: error_4.message
    });
  });
};
exports.getConditionalsReq = function (req_8, res_4, arg3_13) {
  var q_3 = req_8.locals.q;
  var value_62 = req_8.locals.fl || [];
  var optionalParam_2 = rh.getOptionalParam(req_8.query, "TAG", "string");
  if (optionalParam_2) q_3 = rh.combineQand(q_3, {
    "codeitems.creatorstate": new RegExp(optionalParam_2)
  });
  var value_63;
  var projItem_3 = req_8.locals.projItem;
  if (req_8.locals.deviceId) {
    if (projItem_3.protocolId && projItem_3.parentId == projItem_3.protocolId) {
      value_63 = [projItem_3.id, projItem_3.parentId];
    } else value_63 = [req_8.locals.deviceId];
  } else {
    if (arg3_13) value_63 = _.map(sift(arg3_13, director.ItemTable), "id"); else value_63 = _.map(director.ItemTable, "id");
  }
  exports.getCommandCache().then(function (arg1_53) {
    var value_64 = sift({
      deviceId: {
        $in: value_63
      }
    }, arg1_53.ProgrammingCache.conditionals);
    return Promise.map(value_64, function (arg1_54) {
      return exports.unTemplateEvent(arg1_54.deviceId, _.clone(arg1_54));
    }).then(function (arg1_55) {
      if (q_3) arg1_55 = rh.loadQ(q_3, arg1_55);
      arg1_55 = rh.filterItems(arg1_55, value_62, false);
      res_4.send(arg1_55);
    });
  }).catch(function (error_5) {
    res_4.status(400).send({
      error: error_5.message
    });
  });
};
exports.getLoopsReq = function (req_9, res_5, arg3_14) {
  var q_4 = req_9.locals.q;
  var value_65 = req_9.locals.fl || [];
  var optionalParam_3 = rh.getOptionalParam(req_9.query, "TAG", "string");
  if (optionalParam_3) q_4 = rh.combineQand(q_4, {
    "codeitems.creatorstate": new RegExp(optionalParam_3)
  });
  var value_66;
  var projItem_4 = req_9.locals.projItem;
  if (req_9.locals.deviceId) {
    if (projItem_4.protocolId && projItem_4.parentId == projItem_4.protocolId) {
      value_66 = [projItem_4.id, projItem_4.parentId];
    } else value_66 = [req_9.locals.deviceId];
  } else {
    if (arg3_14) value_66 = _.map(sift(arg3_14, director.ItemTable), "id"); else value_66 = _.map(director.ItemTable, "id");
  }
  exports.getCommandCache().then(function (arg1_56) {
    var value_67 = sift({
      deviceId: {
        $in: value_66
      }
    }, arg1_56.ProgrammingCache.loops);
    Promise.map(value_67, function (arg1_57) {
      return exports.unTemplateEvent(arg1_57.deviceId, _.clone(arg1_57));
    }).then(function (arg1_58) {
      if (q_4) arg1_58 = rh.loadQ(q_4, arg1_58);
      arg1_58 = rh.filterItems(arg1_58, value_65, false);
      res_5.send(arg1_58);
    });
  }).catch(function (error_6) {
    res_5.status(400).send({
      error: error_6.message
    });
  });
};
function updategetEventsCache(arg1_59, arg2_21, arg3_15, arg4_11, arg5_5) {
  return Promise.all([getCodeItemCache(), exports.getCommandCache()]).spread(function (arg1_60, arg2_22) {
    var value_68 = sift({
      deviceId: {
        $in: arg1_59
      }
    }, arg2_22.ProgrammingCache.events);
    return exports.enhanceEventMetaData(value_68, arg2_21, arg3_15, arg1_60, arg2_22);
  }).then(function (arg1_61) {
    if (arg4_11) arg1_61 = rh.loadQ(arg4_11, arg1_61);
    if (arg5_5 && Array.isArray(arg5_5) && arg5_5.length > 0) arg1_61 = rh.filterItems(arg1_61, arg5_5, false);
    return arg1_61;
  }).catch(function (error_7) {
    logger.error("updategetEventsCache error: " + error_7.message);
    logger.error(error_7.stack);
  });
}
var getEventsCache = queueAndThrottle.cacheWithArgs({
  cachedFunction: updategetEventsCache,
  cacheTimeout: 0,
  cacheName: "updategetEventsCache"
});
exports.getEventsReq = function (req_10, res_6, arg3_16) {
  var q_5 = req_10.locals.q;
  var value_69 = req_10.locals.fl || [];
  var value_70;
  if (req_10.params.eventId) value_70 = Number(req_10.params.eventId);
  var optionalParam_4 = rh.getOptionalParam(req_10.query, "TAG", "string");
  if (optionalParam_4) q_5 = rh.combineQand(q_5, {
    "codeitems.creatorstate": new RegExp(optionalParam_4)
  });
  var optionalParam_5 = rh.getOptionalParam(req_10.query, "ALLEVENTS", "boolean");
  var value_71;
  var projItem_5 = req_10.locals.projItem;
  var callback_2 = function () {
    if (req_10.locals.deviceId) {
      if (typeof value_70 == "undefined" && projItem_5.protocolId && projItem_5.parentId == projItem_5.protocolId) {
        value_71 = [projItem_5.id, projItem_5.parentId];
      } else value_71 = [req_10.locals.deviceId];
    } else {
      if (arg3_16 && typeof arg3_16 != "function") value_71 = _.map(sift(arg3_16, director.ItemTable), "id"); else value_71 = _.map(director.ItemTable, "id");
    }
  };
  callback_2();
  var value_72 = null;
  var SUBSCRIPTIONCLIENT_2 = req_10.query.SUBSCRIPTIONCLIENT;
  if (SUBSCRIPTIONCLIENT_2) {
    var items_9 = [];
    var callback_3 = function () {
      return getCodeItemCache().then(function () {
        return getEventsCache.enqueue(value_71, value_70, optionalParam_5, q_5, value_69);
      }).then(function (arg1_62) {
        items_9 = JSON.parse(JSON.stringify(arg1_62));
        value_72.emitToClient(items_9);
      });
    };
    var value_73 = _.throttle(callback_3, 1000, {
      leading: false,
      trailing: true
    });
    value_72 = ev.addSubscription({
      route: req_10.path,
      url: req_10.originalUrl
    });
    var subscriptionId_2 = value_72.initSubscription(req_10);
    value_72.addEvent("bCodeItemsUpdated");
    value_72.addEvent("bOnItemAdded");
    value_72.addEvent({
      OnSystemEvent: "OnProjectNew"
    });
    value_72.addEvent({
      OnSystemEvent: "OnItemRemoved"
    });
    value_72.on("OnSystemEvent", function (arg1_63) {
      callback_2();
    });
    value_72.on("bOnItemAdded", function () {
      callback_2();
      value_73();
    });
    value_72.on("bCodeItemsUpdated", function () {
      value_73();
    });
    value_72.on("end", function () {});
    value_72.on("start", function () {
      getEventsCache.enqueue(value_71, value_70, optionalParam_5, q_5, value_69).then(function (arg1_64) {
        items_9 = JSON.parse(JSON.stringify(arg1_64));
        value_72.emitToClient(items_9);
      }).catch(function (error_8) {
        res_6.status(400).send({
          error: error_8.message
        });
      });
    });
    value_72.init(SUBSCRIPTIONCLIENT_2);
    res_6.send({
      subscriptionId: subscriptionId_2
    });
  } else {
    getCodeItemCache().then(function (arg1_65) {
      return getEventsCache.enqueue(value_71, value_70, optionalParam_5, q_5, value_69);
    }).then(function (arg1_66) {
      res_6.send(arg1_66);
    }).catch(function (error_9) {
      res_6.status(400).send({
        error: error_9.message
      });
    });
  }
};
exports.deleteCodeItem = function (req_11, res_7) {
  var value_74 = "<c4soap name=\"RemoveCodeItem\" session=\"0\" operation=\"RWX\" category=\"composer\" async=\"True\"><param name=\"iddevice\" " + "type=\"number\">{0}</param><param name=\"idevent\" type=\"number\">{1}</param><param name=\"idcodeitem\" type=\"number\">{2}</param></c4soap>";
  var value_75;
  var value_76;
  if (req_11.params.eventId) value_75 = Number(req_11.params.eventId);
  if (req_11.params.codeItemId) value_76 = Number(req_11.params.codeItemId);
  var value_77 = rh.onWithTimeout(director, "OnCodeItemRemoved", function (arg1_67) {
    if (arg1_67.idcodeitem == value_76 && arg1_67.idevent == value_75 && arg1_67.iddevice == req_11.locals.deviceId) {
      value_77({
        clear: true,
        removeListener: true
      });
      getCodeItemCache().then(function () {
        res_7.send({});
      });
    }
  }, function (arg1_68) {
    if (arg1_68 == "timeout") res_7.status(400).send({
      error: "Error removing code item. (" + arg1_68 + ")"
    });
  }, 10000);
  var value_78 = value_74.format(req_11.locals.deviceId, value_75, value_76);
  director.c4soapAsync(value_78);
};
exports.addCodeItem = function (arg1_69, arg2_23, arg3_17, arg4_12) {
  var value_79;
  return getCommandCache().then(function (value_79Arg) {
    value_79 = value_79Arg;
    return exports.buildCodeItemFromJSON(arg1_69, Number(arg2_23), arg3_17, arg4_12, value_79);
  }).then(function (arg1_70) {
    return new Promise(function (resolve_3, reject_2) {
      var value_80;
      function helper_2(arg1_71, arg2_24) {
        if (typeof arg2_24 == "undefined") arg2_24 = 1;
        if (typeof value_80 == "undefined") {
          if (arg2_24++ < 10) {
            setTimeout(function () {
              helper_2(arg1_71, arg2_24);
            }, 100);
            logger.info("Retrying wait for codeItem insertion ", arg2_24);
            return;
          } else {
            reject_2(new Error("Never caught an OnCodeItemAdded event for eventId " + arg2_23 + " deviceId " + arg1_69));
          }
        }
        if (arg1_71.iddevice != arg1_69) return;
        if (arg1_71.idevent != Number(arg2_23)) return;
        if (arg1_71.idcodeitem != value_80) return;
        value_81({
          clear: true,
          removeListener: true
        });
        var value_82 = director.ItemTableIndexedByDevice[arg1_71.iddevcmdcond];
        var value_83 = {};
        var value_84 = "";
        if (arg1_71.displayname) {
          value_84 = arg1_71.displayname.replace(/NAME/, itemToString(value_82));
          value_84 = processEventDescription(value_84);
        }
        value_83.deviceId = arg1_71.iddevice;
        value_83.eventId = arg1_71.idevent;
        value_83.parentCodeItemId = arg1_71.idparent;
        value_83.beforeCodeItemId = arg1_71.idbefore;
        value_83.type = arg1_71.type;
        value_83.codeItem = arg1_71.commandconditional.devicecommand;
        if (!value_83.codeItem) value_83.codeItem = arg1_71.commandconditional.deviceconditional;
        if (!value_83.codeItem) value_83.codeItem = arg1_71.commandconditional.deviceloop;
        if (value_83.codeItem) {
          if (value_83.codeItem.params == "") value_83.codeItem.params = [];
          if (!Array.isArray(value_83.codeItem.params)) value_83.codeItem.params = [value_83.codeItem.params];
          value_83.codeItem.codeItemId = arg1_71.idcodeitem;
          value_83.codeItem.deviceid = arg1_71.iddevcmdcond;
          value_83.codeItem.display = value_84;
        }
        value_83.creator = arg3_17.creator;
        value_83.creatorState = arg3_17.creatorState;
        cleanCodeItems(value_83.codeItem);
        traverseCodeItem(value_83, value_79).then(function () {
          var value_85 = director.ItemTableIndexedByDevice[arg1_71.iddevcmdcond];
          var items_10 = [Promise.resolve()];
          var commandCacheFilename_2 = exports.getCommandCacheFilename(value_85);
          var value_86 = value_79.jsItems[commandCacheFilename_2];
          if (value_86 && value_86.filterCodeItem) {
            items_10.push(value_86.filterCodeItem(value_83.codeItem, value_85.id));
          }
          return Promise.all(items_10);
        }).then(function () {
          getCodeItemCache().then(function () {
            resolve_3(value_83);
          });
        });
      }
      var value_81 = rh.onWithTimeout(director, "OnCodeItemAdded", helper_2, function (arg1_72) {
        reject_2(new Error("Error getting codeitem after adding (" + arg1_72 + ")"));
      }, 10000);
      director.c4soapAsync(arg1_70).then(function (arg1_73) {
        value_80 = Number(rh.parseXML(arg1_73).c4soap.$t);
      });
    });
  });
};
exports.postCommand = function (req_12, res_8) {
  exports.addCodeItem(req_12.locals.deviceId, Number(req_12.params.eventId), req_12.body, "command").then(function (arg1_74) {
    res_8.send(arg1_74);
  }).catch(function (error_10) {
    res_8.status(400).send({
      error: error_10.message,
      stack: error_10.stack
    });
  });
};
exports.postConditional = function (req_13, res_9) {
  exports.addCodeItem(req_13.locals.deviceId, Number(req_13.params.eventId), req_13.body, "conditional").then(function (arg1_75) {
    res_9.send(arg1_75);
  }).catch(function (error_11) {
    res_9.status(400).send({
      error: error_11.message,
      stack: error_11.stack
    });
  });
};
exports.postLoop = function (req_14, res_10) {
  exports.addCodeItem(req_14.locals.deviceId, Number(req_14.params.eventId), req_14.body, "loop").then(function (arg1_76) {
    res_10.send(arg1_76);
  }).catch(function (error_12) {
    res_10.status(400).send({
      error: error_12.message,
      stack: error_12.stack
    });
  });
};
exports.triggerEventPromise = function (arg1_77, arg2_25) {
  return director.sendCommandPromise("ExecuteCommand", {
    iddevice: arg1_77,
    idevent: arg2_25
  }, true).then(function (arg1_78) {
    return arg1_78;
  });
};
exports.triggerEvent = function (req_15, res_11) {
  exports.triggerEventPromise(req_15.locals.deviceId, req_15.params.eventId).then(function () {
    res_11.send({});
  }).catch(function (error_13) {
    res_11.status(400).send({
      error: error_13.message
    });
  });
};
exports.addControlPromise = function (arg1_79, arg2_26, req_16, commandArg) {
  if (commandArg == "DELAY") {
    if (!isNaN(Number(req_16.time))) {
      req_16.params = [{
        name: "time",
        value: req_16.time,
        type: "INTEGER"
      }];
      delete req_16.time;
    } else {
      res.status(400).send({
        error: "time paramater is not a number."
      });
      return;
    }
  }
  req_16.command = commandArg;
  req_16.deviceId = 100000;
  return exports.addCodeItem(arg1_79, arg2_26, req_16, "command");
};
exports.addControl = function (arg1_80) {
  return function (req_17, res_12) {
    var value_87;
    if (req_17.params.eventId) value_87 = Number(req_17.params.eventId);
    var body_2 = req_17.body;
    var deviceId_3 = req_17.locals.deviceId;
    exports.addControlPromise(deviceId_3, value_87, body_2, arg1_80).then(function (arg1_81) {
      res_12.send(arg1_81);
    }).catch(function (error_14) {
      res_12.status(400).send({
        error: error_14.message,
        stack: error_14.stack
      });
    });
  };
};
exports.alterCodeItem = function (req_18, res_13) {
  var value_88;
  var value_89;
  if (req_18.params.eventId) value_88 = Number(req_18.params.eventId);
  if (req_18.params.codeItemId) value_89 = Number(req_18.params.codeItemId);
  if (req_18.body && typeof req_18.body.enabled != "undefined") {
    var value_90 = "<c4soap name=\"EnableCodeItem\" session=\"0\" operation=\"RWX\" category=\"composer\" async=\"True\">" + "<param name=\"iddevice\" type=\"number\">{0}</param>" + "<param name=\"idevent\" type=\"number\">{1}</param>" + "<param name=\"idcodeitem\" type=\"number\">{2}</param>" + "<param name=\"enable\" type=\"bool\">{3}</param>" + "</c4soap>";
    var value_91 = value_90.format(req_18.locals.deviceId, value_88, value_89, req_18.body.enabled ? 1 : 0, beforeCodeItemId_2);
    director.c4soapAsync(value_91).then(function () {
      res_13.send({});
    }).catch(function (error_15) {
      res_13.status(400).send({
        error: error_15.message
      });
    });
  } else {
    var value_92 = "<c4soap name=\"MoveCodeItem\" session=\"0\" operation=\"RWX\" category=\"composer\" async=\"True\"><param name=\"iddevice\" " + "type=\"number\">{0}</param><param name=\"idevent\" type=\"number\">{1}</param>" + "<param name=\"idcodeitem\" type=\"number\">{2}</param>" + "<param name=\"idnewparentcodeitem\" type=\"number\">{3}</param>" + "<param name=\"idBeforeCodeItem\" type=\"number\">{4}</param>" + "</c4soap>";
    var parentCodeItemId_2 = req_18.body.parentCodeItemId;
    var beforeCodeItemId_2 = req_18.body.beforeCodeItemId;
    if (isNaN(Number(parentCodeItemId_2))) {
      res_13.status(400).send({
        error: "idnewparentcodeitem must be a number"
      });
      return;
    }
    if (isNaN(Number(beforeCodeItemId_2))) {
      res_13.status(400).send({
        error: "idbeforecodeitem must be a number"
      });
      return;
    }
    var value_93 = value_92.format(req_18.locals.deviceId, value_88, value_89, parentCodeItemId_2, beforeCodeItemId_2);
    director.c4soapAsync(value_93).then(function () {
      res_13.send({});
    }).catch(function (error_16) {
      res_13.status(400).send({
        error: error_16.message
      });
    });
  }
};
function formatDisplay(arg1_82, arg2_27) {
  var value_94 = arg1_82.match(/\{(\w+)\}/);
  var arg1_82_2 = arg1_82;
  for (var value_95 = 1; value_95 < value_94.length; value_95++) {
    arg1_82_2 = arg1_82_2.replace("{" + value_94[value_95] + "}", arg2_27[value_94[value_95]]);
  }
  return arg1_82_2;
}
exports.buildValueIdListFromCSV = function (arg1_83) {
  var value_96 = arg1_83.split(",");
  for (var value_97 = 0; value_97 < value_96.length; value_97++) {
    var value_98 = value_96[value_97];
    value_96[value_97] = {
      value: value_98,
      display: value_98
    };
  }
  return value_96;
};
function findDisplayParam(arg1_84, arg2_28, arg3_18) {
  for (var value_99 in arg1_84.origParams) {
    var value_100 = arg1_84.origParams[value_99];
    if (value_100.name == arg2_28) {
      if (value_100.values) {
        for (var value_101 in value_100.values) {
          var value_102 = value_100.values[value_101];
          if (value_102[value_100.valueField] == arg3_18) {
            value_102.type = value_100.valueType;
            value_102.paramnumber = value_99;
            if (typeof value_102.display == "undefined") {
              value_102.display = value_100.valueDisplay;
              var value_103 = /{(\w+)}/g;
              var value_104;
              while (value_104 = value_103.exec(value_100.valueDisplay)) {
                value_102.display = value_102.display.replace(value_104[0], value_102[value_104[1]]);
              }
            }
            return value_102;
          }
          if (value_102[value_100.valueField] == arg3_18) {
            value_102.type = value_100.valueType;
            value_102.display = formatDisplay(value_100.valueDisplay, value_102);
            value_102.paramnumber = value_99;
            return value_102;
          }
        }
      } else return {
        value: arg3_18,
        type: value_100.valueType,
        display: arg3_18,
        paramnumber: value_99
      };
    }
  }
  return null;
}
exports.findDisplayParam = findDisplayParam;
function formatCmdCondDisplay(req_19) {
  if (!req_19.origDisplay || req_19.origDisplay === "") {
    logger.warn("No display to format");
    req_19.formattedDisplay = "";
    return;
  }
  let origDisplay_2 = req_19.origDisplay;
  logger.info("Display to format: " + origDisplay_2);
  let params_2 = req_19.params;
  if (!Array.isArray(params_2)) {
    let items_11 = [];
    _.map(params_2, (arg1_85, arg2_29) => {
      items_11.push({
        name: arg2_29,
        value: arg1_85
      });
    });
    params_2 = items_11;
  }
  for (let value_107 in params_2) {
    let value_108 = params_2[value_107];
    var display_2 = value_108.display;
    var value_105 = value_108.value;
    var value_106 = value_107;
    let value_109;
    if (!display_2) {
      value_109 = findDisplayParam(req_19, value_108.name, value_108.value);
      if (value_109) {
        display_2 = value_109.display;
        value_106 = value_109.paramnumber;
      }
    }
    logger.info("Params to format display - paramnumber: " + value_106 + ", paramdisplay: " + display_2 + ", paramvalue: " + value_105);
    if (origDisplay_2.indexOf("PARAM:" + value_106) !== -1) {
      if (value_109 === null) {
        logger.warn("Unknown or invalid parameter to display");
        origDisplay_2 = origDisplay_2.replace("PARAM:" + value_106, value_105);
      } else {
        origDisplay_2 = origDisplay_2.replace("PARAM:" + value_106, display_2);
      }
    }
    if (origDisplay_2.indexOf("PARAMVALUE:" + value_106) !== -1) {
      origDisplay_2 = origDisplay_2.replace("PARAMVALUE:" + value_106, value_105);
    }
  }
  req_19.formattedDisplay = origDisplay_2;
}
exports.formatCmdCondDisplay = formatCmdCondDisplay;
exports.codeItemTypetoNameMap = {
  1: "command",
  2: "conditional",
  3: "loop"
};
exports.buildCodeItemFromJSON = function (arg1_86, arg2_30, req_20, arg4_13, arg5_6) {
  var value_110 = req_20.command || req_20.conditional || req_20.loop || req_20.name;
  if (!value_110) {
    throw new Error("Must include a command or conditional name");
  }
  if (!req_20.params) req_20.params = req_20.tParams;
  if (!req_20.params) req_20.params = {};
  var items_12 = _.map(req_20.params, "name");
  if (!value_110) {
    req_20.command = req_20.command.command;
    value_110 = req_20.command;
    req_20.params = req_20.command.params;
    items_12 = _.map(req_20.params, "name");
  }
  var value_111 = 1;
  if (arg4_13 == "conditional" || value_111 == 2) {
    value_111 = 2;
  } else if (arg4_13 == "loop" || value_111 == 3) {
    value_111 = 3;
  }
  if (typeof value_110 != "string") {
    throw new Error(arg4_13 + " must be a string.");
  }
  var value_112 = "<c4soap name=\"AddCodeItem\" session=\"0\" operation=\"RWX\" category=\"composer\" async=\"False\">" + "<param name=\"iddevice\" type=\"number\">{0}</param>" + "<param name=\"idevent\" type=\"number\">{1}</param>" + "<param name=\"idparentcodeitem\" type=\"number\">{2}</param>" + "<param name=\"idbeforecodeitem\" type=\"number\">{3}</param>" + "<param name=\"type\" type=\"number\">{4}</param>" + "<param name=\"idcmdconddevice\" type=\"number\">{5}</param>" + "<param name=\"displayname\" type=\"string\">{6}</param>" + "<param name=\"idcreator\" type=\"number\">{7}</param>" + "<param name=\"creatorstate\" type=\"string\">{8}</param>" + "<param name=\"cmdcond\" type=\"string\">";
  var value_113 = director.ItemTableIndexedByDevice[req_20.deviceId];
  return Promise.resolve().then(function () {
    if (value_111 == 1) {
      return getItemCommands(value_113.id, value_110, items_12, arg5_6);
    } else if (value_111 == 2) {
      return getItemConditionals(value_113.id, value_110, items_12, arg5_6);
    } else if (value_111 == 3) {
      return getItemLoops(value_113.id, value_110, items_12, arg5_6);
    }
  }).then(function (arg1_87) {
    var value_114 = arg1_87[0];
    if (!value_114) {
      throw new Error("Unable to find item cmd/cond:" + value_113.id);
    }
    var commandCacheFilename_3 = exports.getCommandCacheFilename(value_113);
    var value_115 = arg5_6.jsItems[commandCacheFilename_3];
    var value_116;
    var display_3 = value_114.display;
    req_20.origDisplay = value_114.display || "";
    req_20.origParams = JSON.parse(JSON.stringify(value_114.params || ({})));
    if (value_115 && value_115.buildCommandConditional) {
      value_115.buildCommandConditional(req_20);
      value_116 = req_20.cmdCondBody;
      if (value_116) {
        formatCmdCondDisplay(req_20);
        display_3 = req_20.formattedDisplay;
      } else {
        value_110 = req_20.command;
        if (arg4_13 == "conditional" || value_111 == 2) {
          value_110 = req_20.conditional;
          value_111 = 2;
        } else if (arg4_13 == "loop" || value_111 == 3) {
          value_110 = req_20.loop;
          value_111 = 3;
        }
      }
    }
    var params_3 = req_20.params;
    if (!params_3) params_3 = req_20.tParams;
    if (!req_20.cmdCondBody) {
      var value_117 = "<devicecommand><command>{0}</command>";
      var value_118 = "</devicecommand>";
      if (value_111 != 1) {
        value_117 = "<deviceconditional><name>{0}</name>";
        value_118 = "</deviceconditional>";
      }
      value_116 = value_117.format(value_110);
      if (value_111 == 2 || value_111 == 3) {
        var param_4 = exports.getParam(req_20.params, "__CONDITIONAL");
        if (param_4) {
          value_116 += "<conditional>" + param_4.value + "</conditional>";
        }
      }
      var value_119 = "";
      if (value_114.owneridtype !== "variable") value_119 = "<params>"; else {}
      if (!req_20.formattedDisplay) {
        formatCmdCondDisplay(req_20);
      }
      display_3 = req_20.formattedDisplay;
      var value_120 = "";
      if (value_114.owneridtype == "variable") {
        value_120 = "<param><name>{0}</name><type>{1}</type<value><{2}</value></param>";
      } else {
        value_120 = "<param><name>{0}</name><value type=\"{1}\"><static>{2}</static></value></param>";
      }
      if (params_3) _.each(params_3, function (arg1_88, nameArg) {
        if (!arg1_88.name) arg1_88.name = nameArg;
        if (arg1_88.name != "__CONDITIONAL") {
          if (!arg1_88.type) arg1_88.type = (typeof arg1_88.value).toUpperCase();
          if (arg1_88.type == "INTEGER") arg1_88.type = "INT";
          value_119 += value_120.format(arg1_88.name, arg1_88.type, arg1_88.value);
        }
      });
      if (value_114.owneridtype !== "variable") value_119 += "</params>";
      value_116 += value_119;
      value_116 += value_118;
    }
    var value_121 = req_20.creatorState || "";
    if (typeof req_20.creatorState == "object") value_121 = JSON.stringify(req_20.creatorState);
    var value_122 = value_112.format(arg1_86, arg2_30, req_20.parentCodeItemId, req_20.beforeCodeItemId, value_111, req_20.deviceId, display_3, req_20.creator || "", value_121);
    value_122 += value_116 + "</param></c4soap>";
    return value_122;
  });
};
exports.unTemplate = function (arg1_89, arg2_31) {
  return Promise.map(arg2_31, function (arg1_90) {
    return exports.unTemplateEvent(arg1_89, arg1_90);
  });
};
exports.unTemplateEvent = function (deviceIdArg, arg2_32, arg3_19) {
  var value_123 = _.clone(arg2_32);
  value_123.deviceId = deviceIdArg;
  if (value_123.description) {
    value_123.display = value_123.description;
    delete value_123.description;
  }
  if (deviceIdArg) {
    if (value_123.name) {
      if (typeof arg3_19 != "undefined") value_123.name = value_123.name.replace(/VALUE/, arg3_19);
      value_123.name = value_123.name.replace(/NAME/, itemToString(director.ItemTableIndexedByDevice[deviceIdArg]));
    }
    if (value_123.display) {
      if (typeof arg3_19 != "undefined" && typeof arg3_19 != "object") value_123.display = value_123.display.replace(/VALUE/, arg3_19);
      value_123.display = processEventDescription(value_123.display);
      value_123.display = value_123.display.replace(/NAME/, itemToString(director.ItemTableIndexedByDevice[deviceIdArg]));
    }
    return value_123;
  } else return arg2_32;
};
exports.getDeviceVariableConditionals = function (arg1_91) {
  var items_13 = [];
  logger.silly("deviceVariableConditionals tbd");
  return Promise.resolve(items_13);
};
function readEscapedString(arg1_92, arg2_33, arg3_20) {
  var value_124 = false;
  var items_14 = [""];
  for (var arg2_33_2 = arg2_33; arg2_33_2 < arg1_92.length; arg2_33_2++) {
    var value_125 = arg1_92[arg2_33_2];
    if (!value_124) {
      if (value_125 == "\\") {
        value_124 = true;
        continue;
      } else if (value_125 == "\"") {
        arg3_20.val = arg2_33_2 + 1;
        return items_14.join("");
      }
    } else {
      value_124 = false;
    }
    items_14.push(value_125);
  }
  arg3_20.val = -1;
  return null;
}
function formatVarValue(arg1_93) {
  if (arg1_93.indexOf("DEV:") == 0) {
    let value_126 = "";
    let value_127 = _.compact(arg1_93.substr(4).split(","));
    for (let value_128 = 0; value_128 < value_127.length; value_128++) {
      let number = Number(value_127[value_128]);
      if (!isNaN(number)) {
        if (value_126.length > 0) value_126 += ", ";
        let value_129 = director.ItemTableIndexedByDevice[number];
        if (value_129) {
          if (value_129.parentId != 1) value_126 += director.ItemTableIndexedByDevice[value_129.parentId].name + "->" + value_129.name; else value_126 += value_129.name;
        } else value_126 += number.toString();
      }
    }
    return value_126;
  } else if (arg1_93.indexOf("VAR:") == 0) {
    let value_130 = "";
    let value_131 = arg1_93.substr(4).split(",");
    if (value_131.length >= 2) {
      let value_132 = sift({
        deviceid: Number(value_131[0]),
        variableid: Number(value_131[1])
      }, director.VariablesTable)[0];
      value_130 = variableToString(value_132) + " (" + value_132.deviceid + ", " + value_132.variableid + ")";
    }
    return value_130;
  }
  return arg1_93;
}
function itemToString(arg1_94) {
  var value_133 = "";
  var value_134;
  if (arg1_94.type == 6 || arg1_94.type == 7) value_134 = director.ItemTableIndexedByDevice[arg1_94.roomId]; else value_134 = director.ItemTableIndexedByDevice[arg1_94.parentId];
  var name_5 = arg1_94.name;
  if (arg1_94.id == arg1_94.protocolId && arg1_94.protocolId) {
    if (firstProxyNameByProtocolId) {
      name_5 = firstProxyNameByProtocolId[arg1_94.protocolId];
    }
  }
  if (value_134) value_133 += value_134.name + " › ";
  value_133 += name_5;
  return value_133;
}
function variableToString(arg1_95) {
  var value_135 = "";
  var value_136 = director.ItemTableIndexedByDevice[arg1_95.deviceid];
  var value_137;
  if (value_136.type == 6 || value_136.type == 7) value_137 = director.ItemTableIndexedByDevice[value_136.roomId]; else value_137 = director.ItemTableIndexedByDevice[value_136.parentId];
  if (value_137) value_135 += value_137.name + " › ";
  value_135 += value_136.name + " › ";
  value_135 += arg1_95.name;
  return value_135;
}
function processEventDescription(arg1_96) {
  if (arg1_96.startsWith("#!\"")) {
    let value_139 = {
      val: 0
    };
    let value_140 = readEscapedString(arg1_96, 3, value_139);
    if (value_140 != null) {
      let value_141 = {};
      while (value_139.val >= 0 && value_139.val < arg1_96.length && arg1_96[value_139.val] == ";") {
        let value_143 = arg1_96.indexOf("=\"", value_139.val + 1);
        if (value_143 > value_139.val + 1) {
          let value_144 = arg1_96.substr(value_139.val + 1, value_143 - value_139.val - 1);
          let value_145 = readEscapedString(arg1_96, value_143 + 2, value_139);
          if (value_145 != null) value_141[value_144] = value_145;
        } else break;
      }
      let items_15 = [""];
      for (let value_142 = 0; value_142 < value_140.length; ) {
        let value_146 = value_140.indexOf("\\", value_142);
        if (value_146 < 0) value_146 = value_140.indexOf("{", value_142);
        if (value_146 < 0) {
          items_15.push(value_140.substr(value_142));
          break;
        }
        switch (value_140[value_146]) {
          case "\\":
            if (value_146 > value_142) items_15.push(value_140.substr(value_142, value_146 - value_142));
            if (value_146 + 1 < value_140.length) items_15.push(value_140[value_146 + 1]);
            value_142 = value_146 + 2;
            break;
          case "{":
            let value_147 = value_140.indexOf("}", value_146 + 1);
            if (value_147 >= 0) {
              items_15.push(value_140.substr(value_142, value_146 - value_142));
              var value_138 = value_140.substr(value_146 + 1, value_147 - value_146 - 1);
              if (value_141[value_138]) items_15.push(formatVarValue(value_141[value_138])); else items_15.push(value_140.substr(value_146, value_147 - value_146 + 1));
              value_142 = value_147 + 1;
            } else {
              items_15.push(value_140.substr(value_142, value_146 - value_142 + 1));
              value_142 = value_146 + 1;
            }
            break;
        }
      }
      return items_15.join("");
    }
    return "";
  } else return arg1_96;
}
function encodeCodeItemDescription(arg1_97, arg2_34) {
  var value_148 = "#!\"" + arg1_97.replace("\\", "\\\\").replace("\"", "\\\"") + "\"";
  _.each(arg2_34, function (arg1_98, arg2_35) {
    value_148 += ";" + arg2_35 + "=\"" + arg1_98.replace("\\", "\\\\").replace("\"", "\\\"") + "\"";
  });
  return value_148;
}
exports.getParam = function (arg1_99, arg2_36) {
  if (Array.isArray(arg1_99)) for (var value_149 in arg1_99) {
    if (arg1_99[value_149].name == arg2_36) return arg1_99[value_149];
  } else return arg1_99[arg2_36];
};
exports.parseJwt = function (arg1_100) {
  return JSON.parse(Buffer.from(arg1_100.split(".")[1], "base64").toString());
};
const keyToSentTimeMap = new Map();
exports.sendAccessLogsToDataLake = function (arg1_101) {
  try {
    const value_150 = 1;
    const value_151 = arg1_101.appKey + "-" + arg1_101.username;
    const value_152 = keyToSentTimeMap.get(value_151);
    if (!value_152 || timeDiffInHours(new Date(), value_152) > value_150) {
      stats.sendJsonText("broker_access", JSON.stringify(arg1_101), "o");
    }
    keyToSentTimeMap.set(value_151, new Date());
  } catch (error_17) {
    logger.error("Error while sending remote connection logs to Data Lake. Error: " + error_17.message);
  }
};
function timeDiffInHours(arg1_102, arg2_37) {
  return Math.floor((arg1_102 - arg2_37) / 1000 / 60 / 60);
}
exports.ProgrammingCache = null;
exports.jsItems = null;
var codeItemCacheDirtyItems = [];
var codeItemCache = null;
var codeItemCacheHash = {};
var firstProxyNameByProtocolId = null;
var getCommandCacheThrottled;
var getCommandCache;
function setupProgrammingCache() {
  var value_153 = config.get("WarmUpCommandCache");
  if (typeof value_153 == "undefined") value_153 = true;
  if (value_153) {
    setTimeout(function () {
      if (exports.ProgrammingCache == null) {
        getCommandCache();
      }
    }, 10 * 60 * 1000);
  }
  director.on("OnCodeItemAdded", function (arg1_103) {
    codeItemCacheDirtyItems.push({
      eventId: arg1_103.idevent,
      deviceId: arg1_103.iddevice
    });
    value_157.invalidateCache();
    getEventsCache.clear();
    director.emitEvent("bCodeItemsUpdated", {
      id: arg1_103.iddevice
    });
  });
  director.on("OnCodeItemRemoved", function (arg1_104) {
    codeItemCacheDirtyItems.push({
      eventId: arg1_104.idevent,
      deviceId: arg1_104.iddevice
    });
    value_157.invalidateCache();
    getEventsCache.clear();
    director.emitEvent("bCodeItemsUpdated", {
      id: arg1_104.iddevice
    });
  });
  director.on("OnCodeItemMoved", function (arg1_105) {
    codeItemCacheDirtyItems.push({
      eventId: arg1_105.idevent,
      deviceId: arg1_105.iddevice
    });
    value_157.invalidateCache();
    getEventsCache.clear();
    director.emitEvent("bCodeItemsUpdated", {
      id: arg1_105.iddevice
    });
  });
  director.on("OnCodeItemEnabled", function (arg1_106) {
    codeItemCacheDirtyItems.push({
      eventId: arg1_106.idevent,
      deviceId: arg1_106.iddevice
    });
    value_157.invalidateCache();
    getEventsCache.clear();
    director.emitEvent("bCodeItemsUpdated", {
      id: arg1_106.iddevice
    });
  });
  exports.getCommandCacheFilename = function (arg1_107) {
    var control_2 = arg1_107.control;
    if (!control_2) control_2 = arg1_107.proxy;
    if (!control_2) control_2 = arg1_107.name;
    return control_2;
  };
  director.on("bOnItemAdded", function (arg1_108) {
    logger.info("Got bOnItemAdded - About to add to commandsCache");
    value_157.invalidateCache();
    getEventsCache.clear();
    firstProxyNameByProtocolId = null;
    return helper_3(arg1_108.iditem).then(function () {
      logger.info("Got bOnItemAdded - added to commandcache.");
      director.emitEvent("bCodeItemsUpdated", {
        id: arg1_108.iditem
      });
    });
  });
  director.on("OnItemRemoved", function (arg1_109) {
    helper_4(arg1_109.iditem);
    value_157.invalidateCache();
    getEventsCache.clear();
    director.emitEvent("bCodeItemsUpdated", {
      id: arg1_109.iditem
    });
    firstProxyNameByProtocolId = null;
  });
  director.on("OnPIP", function () {
    logger.info("Got PIP - refreshing programming cache.");
    value_157.invalidateCache();
    getCommandCacheThrottled.invalidateCache();
    getEventsCache.clear();
    director.emitEvent("bCodeItemsUpdated", {});
  });
  director.on("bProjectNew", function () {
    value_157.invalidateCache();
    getCommandCacheThrottled.invalidateCache();
    getEventsCache.clear();
    director.emitEvent("bCodeItemsUpdated", {});
    firstProxyNameByProtocolId = null;
  });
  director.on("bProjectLoaded", function () {
    value_157.invalidateCache();
    getCommandCacheThrottled.invalidateCache();
    getEventsCache.clear();
    director.emitEvent("bCodeItemsUpdated", {});
    firstProxyNameByProtocolId = null;
  });
  director.once("bProjectParsedByBroker", function () {
    firstProxyNameByProtocolId = null;
  });
  director.on("bDirectorStatus", function (arg1_110) {
    if (arg1_110 == "disconnected") {
      value_157.invalidateCache();
      getCommandCacheThrottled.invalidateCache();
      getEventsCache.clear();
      director.emitEvent("bCodeItemsUpdated", {});
    }
  });
  director.on("bItemRenamed", function (arg1_111) {
    logger.info("Got bItemRenamed - about to add to commandcache.");
    helper_4(arg1_111.iditem);
    getEventsCache.clear();
    helper_3(arg1_111.iditem).then(function () {
      logger.info("Got bItemRenamed - added to commandcache.");
      director.emitEvent("bCodeItemsUpdated", {});
    });
  });
  var callback_4 = function (arg1_112) {
    value_157.invalidateCache();
    if (arg1_112 && arg1_112.length > 0) {
      getEventsCache.clear();
      for (var value_158 = 0; value_158 < arg1_112.length; value_158++) {
        if (typeof director.ItemTableIndexedByDevice[arg1_112[value_158]] != "undefined") {
          logger.info("command cache change - rebuilding command cache for item " + arg1_112[value_158]);
          value_156.push(arg1_112[value_158], 1);
        }
      }
    } else {
      getCommandCacheThrottled.invalidateCache();
      getEventsCache.clear();
      director.emitEvent("bCodeItemsUpdated", {});
    }
  };
  var value_154 = _.debounceReduce(function (arg1_113) {
    var value_159 = _.uniq(_.map(arg1_113, "id"));
    callback_4(value_159);
  }, 1000, function (arg1_114, arg2_38) {
    return (arg1_114 || []).concat(arg2_38);
  });
  var value_155 = _.debounceReduce(function (arg1_115) {
    logger.info("OnEvent :" + JSON.stringify(arg1_115));
    var value_160 = _.uniq(_.map(arg1_115, "iddevice"));
    callback_4(value_160);
  }, 1000, function (arg1_116, arg2_39) {
    return (arg1_116 || []).concat(arg2_39);
  });
  director.on("bOnItemDataChanged", function (arg1_117) {
    value_154(arg1_117);
  });
  director.on("OnEventAdded", function (arg1_118) {
    value_155(arg1_118);
  });
  director.on("OnEventRemoved", function (arg1_119) {
    value_155(arg1_119);
  });
  director.on("OnEventModified", function (arg1_120) {
    value_155(arg1_120);
  });
  function helper_3(arg1_121) {
    var value_161 = director.ItemTableIndexedByDevice[arg1_121];
    var value_162;
    var value_163;
    if (getCommandCacheThrottled && getCommandCacheThrottled.cachedResults && Array.isArray(getCommandCacheThrottled.cachedResults) && getCommandCacheThrottled.cachedResults[1].jsItems) {
      logger.info("manipulating cache directly", getCommandCacheThrottled.working, getCommandCacheThrottled.cacheTimeoutTID);
      getCommandCacheThrottled.working = true;
      clearTimeout(getCommandCacheThrottled.cacheTimeoutTID);
      getCommandCacheThrottled.cacheTimeoutTID = null;
      value_162 = getCommandCacheThrottled.cachedResults[1].jsItems;
      value_163 = getCommandCacheThrottled.cachedResults[1].ProgrammingCache;
    }
    if (value_161 && value_162 && value_163) {
      return helper_6(value_161, value_162, value_163).then(function () {
        logger.info("done manipulating cache directly");
        getCommandCacheThrottled.working = false;
        getCommandCacheThrottled.cacheTimeoutTID = -1;
        getCommandCacheThrottled.checkNext();
        director.emitEvent("bCodeItemsUpdated", {
          id: arg1_121
        });
        return {
          ProgrammingCache: value_163,
          jsItems: value_162
        };
      });
    } else {
      getCommandCacheThrottled.invalidateCache();
      getCommandCache();
      return Promise.resolve();
    }
  }
  function helper_4(arg1_122) {
    var value_164;
    if (getCommandCacheThrottled && getCommandCacheThrottled.cachedResults && Array.isArray(getCommandCacheThrottled.cachedResults) && getCommandCacheThrottled.cachedResults[1].ProgrammingCache) {
      value_164 = getCommandCacheThrottled.cachedResults[1].ProgrammingCache;
    }
    if (value_164) {
      _.each(value_164, function (arg1_123, arg2_40) {
        var value_165 = sift({
          deviceId: arg1_122
        }, arg1_123);
        for (var value_166 = value_165.length - 1; value_166 >= 0; value_166--) {
          arg1_123.splice(arg1_123.indexOf(value_165[value_166]), 1);
        }
      });
    }
  }
  function helper_5(arg1_124, arg2_41, arg3_21) {
    var items_16 = [];
    if (arg2_41 && arg2_41.getCommands) items_16.push(arg2_41.getCommands(arg1_124.id).then(function (arg1_125) {
      for (var value_167 = 0; value_167 < arg1_125.length; value_167++) {
        arg1_125[value_167].deviceId = arg1_124.id;
        arg3_21.commands.push(arg1_125[value_167]);
      }
    }).catch(function (error_18) {
      logger.warn("Error reading commands for item " + arg1_124.id + " : " + error_18.message + " : " + error_18.stack);
    }));
    if (arg2_41 && arg2_41.getEvents) items_16.push(arg2_41.getEvents(arg1_124.id).then(function (arg1_126) {
      for (var value_168 = 0; value_168 < arg1_126.length; value_168++) {
        arg1_126[value_168].deviceId = arg1_124.id;
        arg3_21.events.push(arg1_126[value_168]);
      }
    }).catch(function (error_19) {
      logger.warn("Error reading events for item " + arg1_124.id + " : " + error_19.message);
    }));
    if (arg2_41 && arg2_41.getConditionals) items_16.push(arg2_41.getConditionals(arg1_124.id).then(function (arg1_127) {
      for (var value_169 = 0; value_169 < arg1_127.length; value_169++) {
        arg1_127[value_169].deviceId = arg1_124.id;
        arg3_21.conditionals.push(arg1_127[value_169]);
      }
      return exports.getDeviceVariableConditionals(arg1_124.id);
    }).then(function (arg1_128) {
      arg3_21.conditionals.push(arg1_128);
    }).catch(function (error_20) {
      logger.warn("Error reading conditionals for item " + arg1_124.id + " : " + error_20.message);
    }));
    if (arg2_41 && arg2_41.getLoops) items_16.push(arg2_41.getLoops(arg1_124.id).then(function (arg1_129) {
      for (var value_170 = 0; value_170 < arg1_129.length; value_170++) {
        arg1_129[value_170].deviceId = arg1_124.id;
        arg3_21.loops.push(arg1_129[value_170]);
      }
    }).catch(function (error_21) {
      logger.warn("Error reading loops for item " + arg1_124.id + " : " + error_21.message);
    }));
    return Promise.all(items_16).then(function () {
      logger.debug("Finished caching programming for item ", arg1_124.id);
      director.emitEvent("bProgrammingCached", {
        id: arg1_124.id
      });
    });
  }
  function helper_6(arg1_130, arg2_42, arg3_22) {
    let commandCacheFilename_4 = exports.getCommandCacheFilename(arg1_130);
    if (commandCacheFilename_4 == "undefined.c4i") {
      return;
    }
    if (typeof arg2_42[commandCacheFilename_4] != "undefined") {
      let value_172 = arg2_42[commandCacheFilename_4];
      return helper_5(arg1_130, value_172, arg3_22);
    }
    if (typeof arg2_42[commandCacheFilename_4] == "object" && Object.keys(arg2_42[commandCacheFilename_4]).length == 0) {
      return;
    }
    if (!fs.existsSync("./programming/" + commandCacheFilename_4 + ".js")) {
      logger.info("Programming for " + commandCacheFilename_4 + " is unimplemented.");
      return Promise.resolve();
    }
    try {
      var value_171 = require("./programming/" + commandCacheFilename_4 + ".js");
      arg2_42[commandCacheFilename_4] = value_171;
      value_171.init(director);
      return helper_5(arg1_130, value_171, arg3_22);
    } catch (error_22) {
      arg2_42[commandCacheFilename_4] = {};
      logger.error("unable to get programming info for " + commandCacheFilename_4 + " c4i: ", error_22.message, error_22.stack);
      return Promise.resolve();
    }
  }
  function helper_7(arg1_131) {
    logger.info("generatingCommandCache");
    var value_173 = {};
    var value_174 = {};
    value_174.commands = [];
    value_174.events = [];
    value_174.conditionals = [];
    value_174.loops = [];
    var value_175 = 0;
    var length_2 = director.ItemTable.length;
    var value_176 = 0;
    status.updateProgressThrottled("programmingCacheProgress", ++value_175, length_2);
    Promise.each(director.ItemTable, function (arg1_132) {
      status.updateProgressThrottled("programmingCacheProgress", ++value_175, length_2);
      if ([1, 6, 7, 8, 9].indexOf(arg1_132.type) != -1) {
        return helper_6(arg1_132, value_173, value_174);
      } else return Promise.resolve();
    }).catch(function (error_23) {
      logger.warn("Exception building programming cache", error_23.message);
      arg1_131(error_23.message);
    }).then(function () {
      if (Math.round(value_176) != 100) status.updateProgressThrottled("programmingCacheProgress", 1, 1);
      logger.info("Finished building commands cache.");
      arg1_131(null, {
        ProgrammingCache: value_174,
        jsItems: value_173
      });
    });
  }
  getCommandCacheThrottled = queueAndThrottle.cache({
    cachedFunction: helper_7,
    cacheTimeout: -1,
    cacheName: "generateCommandCache"
  });
  var value_156 = async.priorityQueue(function (arg1_133, arg2_43) {
    helper_4(arg1_133);
    helper_3(arg1_133).then(function () {
      arg2_43();
    });
  }, 1);
  getCommandCache = exports.getCommandCache = function () {
    logger.info("getCommandCache initiated");
    return new Promise(function (resolve_4, reject_3) {
      getCommandCacheThrottled.enqueue(function (arg1_134, arg2_44) {
        if (arg1_134) {
          reject_3(arg1_134);
        } else {
          resolve_4(arg2_44);
        }
      });
    });
  };
  function helper_8() {
    var codeItemCacheHash_2 = codeItemCacheHash;
    var codeItemCache_2 = codeItemCache;
    return Promise.resolve().then(function () {
      if (codeItemCacheDirtyItems.length == 0 || codeItemCache == null) {
        codeItemCacheHash_2 = {};
        codeItemCache_2 = {};
        return director.getAllCodeItemsAsync().then(function (arg1_135) {
          cleanCodeItems(arg1_135);
          _.each(arg1_135, function (arg1_136, arg2_45) {
            codeItemCacheHash_2[arg1_136.deviceid + ":" + arg1_136.eventid] = arg1_136;
            if (!codeItemCache_2[arg1_136.deviceid]) codeItemCache_2[arg1_136.deviceid] = [];
            codeItemCache_2[arg1_136.deviceid].push(arg1_136);
          });
          logger.info("Finished building codeItem cache.");
        }).then(function () {});
      } else if (codeItemCacheDirtyItems.length > 0) {
        var codeItemCacheDirtyItems_2 = codeItemCacheDirtyItems;
        codeItemCacheDirtyItems = [];
        return Promise.each(codeItemCacheDirtyItems_2, function (arg1_137) {
          return director.getCodeItemsAsync(arg1_137.deviceId, arg1_137.eventId).then(function (arg1_138) {
            cleanCodeItems(arg1_138);
            if (arg1_138.codeItems.length == 0) delete codeItemCacheHash_2[arg1_137.deviceId + ":" + arg1_137.eventId]; else codeItemCacheHash_2[arg1_137.deviceId + ":" + arg1_137.eventId] = arg1_138;
            var value_177 = codeItemCache_2[arg1_137.deviceId];
            if (!value_177) value_177 = codeItemCache_2[arg1_137.deviceId] = [];
            var value_178 = false;
            for (var value_179 = 0; value_179 < value_177.length; value_179++) {
              var value_180 = value_177[value_179];
              if (arg1_138.codeItems.length == 0) {
                value_177.splice(value_179, 1);
                value_178 = true;
              } else if (value_180.eventid == arg1_138.eventid) {
                value_177[value_179] = arg1_138;
                value_178 = true;
              }
            }
            if (!value_178) {
              codeItemCache_2[arg1_137.deviceId].push(arg1_138);
            }
          }).then(function () {});
        });
      }
    }).then(function () {
      codeItemCache = codeItemCache_2;
      codeItemCacheHash = codeItemCacheHash_2;
      return Promise.resolve({
        codeItemCache: codeItemCache_2,
        codeItemCacheHash: codeItemCacheHash_2
      });
    }).catch(function (error_24) {
      logger.error("updateCodeItemCache: error " + error_24.message);
      logger.error(error_24.stack);
      throw error_24;
    });
  }
  var value_157 = queueAndThrottle.cache({
    cachedFunction: helper_8,
    cacheTimeout: -1,
    cacheName: "updateCodeItemCacheQueue"
  });
  getCodeItemCache = exports.getCodeItemCache = function () {
    return value_157.enqueue();
  };
  exports.controlCacheReq = function (req_21, res_14) {
    var ACTION_2 = req_21.query.ACTION;
    if (ACTION_2 == "reset") {
      exports.resetCache();
      console.log("reset programming caches.");
      res_14.send({});
    }
  };
  exports.resetCache = function () {
    getCommandCacheThrottled.invalidateCache();
    value_157.invalidateCache();
    getEventsCache.clear();
  };
}
