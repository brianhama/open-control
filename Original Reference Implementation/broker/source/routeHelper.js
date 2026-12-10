// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var _ = require("lodash");
var sift = require("sift");
var Promise = require("bluebird");
var fs = Promise.promisifyAll(require("fs"));
var Path = require("path");
var mime = require("mime");
var parser = {};
parser.toJson = require("./c4xml2json");
parser.toXml = require("xml2json").toXml;
exports.stringToBoolean = function (input) {
  if (typeof input == "undefined") return false;
  if (typeof input == "boolean") return input;
  switch (input.toString().toLowerCase()) {
    case "false":
    case "no":
    case "0":
    case "":
      return false;
    default:
      return true;
  }
};
exports.getOptionalParam = function (parameters, name, convert) {
  if (typeof parameters == "undefined") return undefined;
  var value_2 = parameters[name];
  if (typeof value_2 == "undefined") return undefined;
  if (typeof convert == "function") return convert(value_2);
  if (typeof convert == "string") {
    if (convert == "boolean") return exports.stringToBoolean(value_2) == true ? true : false; else throw new Error("Unknown tester type");
  } else return value_2;
};
exports.getOptionalQueryParam = function (value_3, defaultValue) {
  if (typeof value_3 == "undefined") return defaultValue; else return value_3;
};
exports.combineQand = function (leftQuery, rightQuery) {
  if (typeof leftQuery == "object" && typeof rightQuery == "object") return {
    $and: [leftQuery, rightQuery]
  }; else if (typeof leftQuery != "undefined" && leftQuery != "") return leftQuery; else if (typeof rightQuery != "undefined" && rightQuery != "") return rightQuery; else return {};
};
exports.parseQ = function (req, res, next) {
  if (!req.locals) req.locals = {};
  var value_4;
  if (req.query.hasOwnProperty("Q")) {
    value_4 = req.query.Q;
  }
  if (req.query.hasOwnProperty("QUERY")) {
    value_4 = req.query.QUERY;
  }
  value_4 = exports.getQFromString(value_4);
  req.locals.q = value_4;
  var items = [];
  if (req.query.hasOwnProperty("FILTER")) items = req.query.FILTER.split(/,/);
  if (req.query.hasOwnProperty("FIELDS")) items = req.query.FIELDS.split(/,/);
  req.locals.fl = items;
  next();
};
exports.getQFromString = function (query_2) {
  if (query_2 != "") {
    if (typeof query_2 == "string") {
      try {
        return exports.parseQForRegexp(query_2);
      } catch (error_2) {
        throw new Error("unable to parse q search parameter: " + error_2.message);
      }
    }
  }
};
exports.trimResponseXMLArray = function (xml_2, elementPath, arrayElement) {
  var c4soap_2 = exports.parser.toJson(xml_2, {
    sanitize: false,
    object: true
  }).c4soap;
  var value_5 = elementPath.split(".");
  if (value_5.length > 1) {
    for (var value_6 = 0; value_6 < value_5.length; value_6++) {
      if (typeof c4soap_2[value_5[value_6]] == "undefined") {
        if (typeof arrayElement == "undefined") return null; else return [];
      }
      c4soap_2 = c4soap_2[value_5[value_6]];
    }
  } else {
    if (!c4soap_2[elementPath]) return [];
    c4soap_2 = c4soap_2[elementPath];
  }
  if (!arrayElement) return c4soap_2;
  if (c4soap_2[arrayElement]) c4soap_2 = c4soap_2[arrayElement]; else c4soap_2 = [];
  if (!Array.isArray(c4soap_2)) c4soap_2 = [c4soap_2];
  return c4soap_2;
};
if (!String.prototype.format) {
  String.prototype.format = function () {
    var arguments_2 = arguments;
    return this.replace(/{(\d+)}/g, function (arg1, arg2) {
      return typeof arguments_2[arg2] != "undefined" ? arguments_2[arg2] : arg1;
    });
  };
}
if (!(("toJSON" in Error.prototype))) {
  Object.defineProperty(Error.prototype, "toJSON", {
    value: function () {
      var value_7 = {};
      Object.getOwnPropertyNames(this).forEach(function (arg1_2) {
        if (arg1_2 === "message") {
          value_7.error = this[arg1_2];
        } else {
          value_7[arg1_2] = this[arg1_2];
        }
      }, this);
      return value_7;
    },
    configurable: true,
    writable: true
  });
}
exports.insertArrayAt = function (array, index, items_2) {
  Array.prototype.splice.apply(array, [index, 0].concat(items_2));
};
exports.pollPromise = function (predicate, intervalMs, timeoutMs) {
  var value_8 = Number(Date.now()) + (timeoutMs || 2000);
  function helper() {
    var value_9 = predicate();
    if (predicate && typeof value_9.then == "function") {
      return value_9.then(function (arg1_3) {
        if (arg1_3) {
          return Promise.resolve(true);
        } else if (Number(new Date()) < value_8) {
          return Promise.delay(intervalMs).then(helper);
        } else {
          return Promise.reject(new Error("timeout"));
        }
      });
    } else {
      if (value_9) {
        return Promise.resolve(true);
      } else if (Number(new Date()) < value_8) {
        return Promise.delay(intervalMs).then(helper);
      } else {
        return Promise.reject(new Error("timeout"));
      }
    }
  }
  return helper();
};
exports.getDerefValue = function (fieldPath, object_2, asArray) {
  var value_10 = fieldPath.split(/\./);
  var object_2_2 = object_2;
  for (var value_11 = 0; value_11 < value_10.length - 1; value_11++) {
    if (typeof object_2_2[value_10[value_11]] != "undefined") object_2_2 = object_2_2[value_10[value_11]]; else return undefined;
  }
  var value_12 = object_2_2[value_10[value_10.length - 1]];
  if (asArray && !Array.isArray(value_12)) {
    if (value_12) value_12 = [value_12]; else value_12 = [];
  }
  return value_12;
};
_.mixin({
  debounceReduce: function (arg1_4, arg2_2, arg3) {
    var value_13, value_14, value_15 = _.debounce(function () {
      var value_13_2 = value_13;
      value_13 = undefined;
      arg1_4.apply(value_14, [value_13_2]);
    }, arg2_2);
    return function () {
      value_14 = this;
      value_13 = arg3.apply(value_14, [value_13, Array.prototype.slice.call(arguments, 0)]);
      value_15();
    };
  }
});
_.mixin({
  deepPick: function (arg1_5) {
    var value_16 = {};
    if (!arg1_5) return value_16;
    var value_17 = Array.prototype.concat.apply(Array.prototype, Array.prototype.slice.call(arguments, 1));
    if (Array.isArray(arg1_5)) value_16 = [];
    this.each(value_17, function (arg1_6) {
      var value_18 = arg1_6.split(".");
      arg1_6 = value_18.shift();
      if (Array.isArray(arg1_5)) {
        var length_2 = arg1_5.length;
        for (var value_19 = 0; value_19 < length_2; value_19++) {
          if (value_16[value_19]) {
            _.merge(value_16[value_19], _.deepPick(arg1_5[value_19], value_17));
          } else {
            value_16[value_19] = _.deepPick(arg1_5[value_19], value_17);
          }
        }
      } else if ((arg1_6 in arg1_5)) {
        if (value_18.length > 0) {
          if (value_16[arg1_6]) {
            var value_20 = _.deepPick(arg1_5[arg1_6], value_18.join("."));
            var value_21 = value_16[arg1_6];
            _.merge(value_21, value_20);
          } else {
            value_16[arg1_6] = _.deepPick(arg1_5[arg1_6], value_18.join("."));
          }
        } else {
          value_16[arg1_6] = arg1_5[arg1_6];
        }
      }
    });
    return value_16;
  }
});
exports.AddressType = {
  AT_UNKNOWN: 0,
  AT_UUID: 1,
  AT_IP: 2,
  AT_ZIGBEE: 3,
  AT_HOSTNAME: 4,
  AT_SSL: 5,
  AT_SSL_HOSTNAME: 6,
  AT_UDS: 7,
  AT_ZWAVE: 8
};
exports.BindingType = {
  BT_BEGIN: 0,
  BT_CONTROL: 1,
  BT_PROXY: 2,
  BT_AUDIO_VIDEO: 3,
  BT_NETWORK: 4,
  BT_VIDEO: 5,
  BT_AUDIO: 6,
  BT_ROOM_CONTROL: 7,
  BT_DEV_NETWORK: 8,
  BT_END: 9
};
exports.BindingTypeMap = {
  0: "BT_BEGIN",
  1: "BT_CONTROL",
  2: "BT_PROXY",
  3: "BT_AUDIO_VIDEO",
  4: "BT_NETWORK",
  5: "BT_VIDEO",
  6: "BT_AUDIO",
  7: "BT_ROOM_CONTROL",
  8: "BT_DEV_NETWORK",
  9: "BT_END"
};
exports.AddressTypeStrings = ["Unknown", "UUID", "IP", "Zigbee", "Hostname", "SSL", "SSL_Hostname", "UDS", "Zwave"];
exports.VariableType = {
  String: 1,
  Number: 2,
  Integer: 2,
  Float: 3,
  Boolean: 4,
  Level: 5,
  State: 6,
  Date: 7,
  Time: 8,
  Room: 9,
  Media: 10,
  List: 11,
  UnsignedLong: 12,
  XML: 13,
  Device: 14
};
exports.VariablesTypeMap = {
  1: "String",
  2: "Number",
  3: "Float",
  4: "Boolean",
  5: "Level",
  6: "State",
  7: "Date",
  8: "Time",
  9: "Room",
  10: "Media",
  11: "List",
  12: "UnsignedLong",
  13: "XML",
  14: "Device"
};
exports.ItemExcludeTags = {
  script: "config"
};
exports.stripTrailingSlash = function (arg1_7) {
  if (arg1_7.substr(-1) == "/") {
    return arg1_7.substr(0, arg1_7.length - 1);
  }
  return arg1_7;
};
if (!String.prototype.decodeHTML) {
  String.prototype.decodeHTML = function () {
    return this.replace(/&quot;/g, "\"").replace(/&gt;/g, ">").replace(/&lt;/g, "<").replace(/&#37;/, "%%").replace(/&amp;/g, "&");
  };
}
if (!String.prototype.encodeHTML) {
  String.prototype.encodeHTML = function () {
    return this.replace(/&/g, "&amp;").replace(/%%/, "&#37;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
  };
}
exports.parseXMLinJSON = function (arg1_8) {
  traverse(arg1_8, function (arg1_9, arg2_3) {
    var value_22 = arg2_3[arg1_9];
    if (typeof value_22 == "string") {
      value_22 = value_22.trim();
      if (value_22[0] == "<" && value_22[value_22.length - 1] == ">" || value_22.search(/&lt;/) == 0) {
        try {
          var xml_3 = parser.toJson("<xml>" + value_22 + "</xml>", {
            sanitize: false,
            object: true
          }).xml;
          arg2_3[arg1_9] = xml_3;
        } catch (error_3) {}
      }
    }
  });
  return arg1_8;
};
exports.deepParseXML = function (arg1_10) {
  var value_23 = parser.toJson(arg1_10, {
    sanitize: false,
    object: true
  });
  return exports.parseXMLinJSON(value_23);
};
exports.parseXML = function (arg1_11) {
  var value_24 = parser.toJson(arg1_11, {
    sanitize: false,
    object: true
  });
  return value_24;
};
function objToElementsObj(arg1_12) {
  if (typeof arg1_12 != "object") {
    return arg1_12;
  } else {
    let value_25 = {};
    _.each(arg1_12, function (arg1_13, arg2_4) {
      value_25[arg2_4] = {
        $t: objToElementsObj(arg1_13)
      };
    });
    return value_25;
  }
}
exports.toObjAsElements = function (arg1_14, arg2_5) {
  var value_26 = {};
  value_26[arg2_5] = objToElementsObj(arg1_14);
  return value_26;
};
exports.parser = parser;
exports.onWithTimeout = function (arg1_15, arg2_6, arg3_2, arg4, arg5) {
  var value_27 = false;
  var callback = function () {
    if (!value_27) {
      value_27 = true;
      arg4.apply(this, arguments);
    }
  };
  var value_28 = setTimeout(function () {
    arg1_15.removeListener(arg2_6, callback_3);
    callback("timeout");
  }, arg5);
  var callback_2 = function (arg1_16) {
    if (arg1_16.clear) clearTimeout(value_28);
    if (arg1_16.removeListener) arg1_15.removeListener(arg2_6, callback_3);
  };
  var callback_3 = function (arg1_17) {
    var arguments_3 = arguments;
    Promise.try(function () {
      arg3_2.apply(this, arguments_3);
    }).catch(function (error_4) {
      clearTimeout(value_28);
      arg1_15.removeListener(arg2_6, callback_3);
      callback(error_4.message);
    });
  };
  arg1_15.on(arg2_6, callback_3);
  return callback_2;
};
var traverse = exports.traverse = function (arg1_18, arg2_7) {
  for (var value_29 in arg1_18) {
    arg2_7.apply(this, [value_29, arg1_18]);
    if (arg1_18[value_29] !== null && typeof arg1_18[value_29] == "object") {
      traverse(arg1_18[value_29], arg2_7);
    }
  }
};
exports.pad = function (arg1_19, arg2_8, arg3_3) {
  var value_30 = "";
  for (var value_31 = 0; value_31 < arg2_8 - arg1_19.length; value_31 += arg3_3.length) {
    value_30 += arg3_3;
  }
  return value_30 + arg1_19;
};
exports.getZigbeeAddress = function (arg1_20) {
  var bignum = require("bignum");
  var value_32 = bignum(arg1_20);
  return exports.pad(bignum.fromBuffer(value_32.toBuffer({
    endian: "big",
    size: 8
  }), {
    endian: "little",
    size: 8
  }).toString(16), 16, "0");
};
exports.interpretRSSI = function (arg1_21) {
  var value_33 = -90;
  var value_34 = -70;
  var value_35 = -40;
  var value_36 = -10;
  var value_37 = 20;
  if (arg1_21 < value_33) return "Exceptional (<" + value_33 + ")";
  if (arg1_21 < value_34) return "Optimal (<" + value_33 + " to " + value_34 + ")";
  if (arg1_21 < value_35) return "Normal (<" + value_34 + " to " + value_35 + ")";
  if (arg1_21 < value_36) return "Noisy (<" + value_35 + " to " + value_36 + ")";
  if (arg1_21 < value_37) return "Very Noisy (<" + value_36 + " to " + value_37 + ")";
  if (arg1_21 >= value_37) return "Abnormal (>" + value_37 + ")";
};
var parseQForRegexp = exports.parseQForRegexp = function (arg1_22) {
  if (!arg1_22) return "";
  if (typeof arg1_22 != "object") arg1_22 = JSON.parse(arg1_22);
  function helper_2(arg1_23, arg2_9) {
    var value_38 = arg2_9[arg1_23];
    if (typeof value_38 == "string") {
      var value_39 = value_38.match(/\/(.+?)\/([gimy]*)$/);
      if (value_39 && value_39.length > 1) {
        arg2_9[arg1_23] = new RegExp(value_39[1], value_39[2]);
      }
    }
  }
  traverse(arg1_22, helper_2);
  return arg1_22;
};
exports.loadQ = function (arg1_24, arg2_10) {
  var value_40;
  if (typeof arg1_24 !== "undefined") {
    if (typeof arg1_24 == "string") arg1_24 = parseQForRegexp(arg1_24);
    value_40 = sift(arg1_24, arg2_10);
  } else {
    value_40 = arg2_10;
  }
  return _.sortBy(value_40, "id");
};
exports.camelcaser = function (arg1_25) {
  return arg1_25.replace(/_(.)/g, function (arg1_26) {
    return arg1_26.toUpperCase();
  }).replace(/_/g, "").replace(/^(.)/, function (arg1_27) {
    return arg1_27.toLowerCase();
  });
};
exports.underscorer = function (arg1_28) {
  return arg1_28.replace(/([A-Z])/g, function (arg1_29) {
    return "_" + arg1_29.toLowerCase();
  });
};
exports.isHexColor = function (arg1_30) {
  return (/^#[0-9A-F]{6}$/i).test(arg1_30);
};
exports.filterItem = function (arg1_31, arg2_11, arg3_4) {
  if (typeof arg3_4 == "undefined") arg3_4 = ["state", "config", "bindingTypes", "hasProperties", "proxies", "UI", "firstProxy", "$loki", "meta"];
  if (arg2_11 && Array.isArray(arg2_11) && arg2_11.indexOf("*") != -1) return arg1_31;
  if (!arg2_11 || arg2_11.length == 0) if (arg3_4) return _.omit(arg1_31, arg3_4); else return arg1_31; else {
    return _.deepPick(arg1_31, arg2_11);
  }
};
exports.filterItems = function (arg1_32, arg2_12, arg3_5) {
  if (Array.isArray(arg1_32)) {
    let items_3 = [];
    var length_3 = arg1_32.length;
    for (var value_41 = 0; value_41 < length_3; value_41++) {
      var value_42 = arg1_32[value_41];
      var value_43 = exports.filterItem(value_42, arg2_12);
      if (Object.keys(value_43).length > 0) items_3.push(value_43);
    }
    if (typeof arg3_5 != "undefined" && arg3_5 == false) return items_3; else return _.sortBy(items_3, "id");
  } else {
    return exports.filterItem(arg1_32, arg2_12);
  }
};
exports.buildError = function (arg1_33, arg2_13, arg3_6, arg4_2) {
  return {
    developerMessage: arg1_33,
    userMessage: arg2_13,
    errorCode: arg3_6,
    "more info": arg4_2
  };
};
exports.mergeChanged = function (arg1_34, arg2_14) {
  let value_44 = false;
  function helper_3(arg1_35, arg2_15) {
    if (!_.isEqual(arg1_35, arg2_15)) {
      value_44 = true;
    }
    return;
  }
  _.mergeWith(arg1_34, arg2_14, helper_3);
  return value_44;
};
exports.compareObjects = function (arg1_36, arg2_16, arg3_7) {
  var items_4 = [];
  if (typeof arg1_36 == "undefined") arg1_36 = {};
  if (typeof arg2_16 == "undefined") arg2_16 = {};
  _.each(arg1_36, function (arg1_37, arg2_17) {
    var value_45 = arg2_16[arg2_17];
    if (typeof value_45 == "undefined") {
      let value_46 = JSON.parse(JSON.stringify(arg1_37));
      value_46.compareStatus = "removed";
      items_4.push(value_46);
    } else {
      var arg1_37_2 = arg1_37;
      if (arg3_7) arg1_37_2 = arg3_7(arg1_37);
      var value_45_2 = value_45;
      if (arg3_7) value_45_2 = arg3_7(value_45);
      if (!objectEquals(arg1_37_2, value_45_2)) {
        let value_47 = JSON.parse(JSON.stringify(value_45));
        value_47.compareStatus = "changed";
        items_4.push(value_47);
      }
    }
  });
  _.each(arg2_16, function (arg1_38, arg2_18) {
    var value_48 = arg1_36[arg2_18];
    if (typeof value_48 == "undefined") {
      var value_49 = _.cloneDeep(arg1_38);
      if (typeof value_49 == "undefined") return "removed";
      value_49.compareStatus = "added";
      items_4.push(value_49);
    }
  });
  return items_4;
};
var objectEquals = exports.objectEquals = function (arg1_39, arg2_19) {
  if (arg1_39 === arg2_19) {
    return true;
  }
  if (arg1_39 === null || arg2_19 === null) {
    return false;
  }
  if (typeof arg1_39 === "object" && typeof arg2_19 === "object") {
    if (arg1_39 instanceof Date) {
      if (!(arg2_19 instanceof Date)) {
        return false;
      }
      return arg1_39.toString() === arg2_19.toString();
    }
    if (Array.isArray(arg1_39)) {
      if (!Array.isArray(arg2_19)) {
        return false;
      }
      if (arg1_39.length !== arg2_19.length) {
        return false;
      }
      var length_4 = arg1_39.length;
      for (var value_50 = 0; value_50 < length_4; value_50++) {
        if (!objectEquals(arg1_39[value_50], arg2_19[value_50])) {
          return false;
        }
      }
      return true;
    } else {
      if (Array.isArray(arg2_19)) {
        return false;
      }
    }
    var value_51;
    for (value_51 in arg2_19) {
      if (typeof arg2_19[value_51] !== "undefined" && typeof arg1_39[value_51] === "undefined") {
        return false;
      }
      if (typeof arg1_39[value_51] !== "undefined" && typeof arg2_19[value_51] === "undefined") {
        return false;
      }
    }
    for (value_51 in arg1_39) {
      if (!objectEquals(arg1_39[value_51], arg2_19[value_51])) {
        return false;
      }
    }
    return true;
  }
  return false;
};
function IsPermitted(arg1_40, arg2_20) {
  return _.every(arg1_40, function (arg1_41) {
    return _.some(arg2_20, function (arg1_42) {
      return arg1_41.indexOf(arg1_42) === 0;
    });
  });
}
exports.genericSubscription = function (req_2, res_2) {
  res_2.locals.query = req_2.query;
  var value_52 = req_2.originalUrl.split("/");
  value_52.pop();
  res_2.locals.path = value_52.join("/");
  if (!res_2.locals.type) res_2.locals.type = "GET";
  res_2.render("genericView", {
    title: res_2.locals.path
  });
};
exports.loadCSV = function (arg1_43) {
  return new Promise(function (resolve_2, reject_2) {
    var items_5 = [];
    var value_53 = "";
    var value_54 = true;
    var value_55 = fs.createReadStream(arg1_43, {
      encoding: "utf8"
    });
    value_55.on("data", function (arg1_44) {
      var value_56, value_57;
      if (value_54) {
        arg1_44 = arg1_44.replace(/^\uFEFF/, "");
        value_54 = false;
      }
      value_56 = (value_53 + arg1_44).split("\n");
      for (value_57 = 0; value_57 < value_56.length - 1; value_57++) {
        if (value_56[value_57] != "") items_5.push(value_56[value_57].split(","));
      }
      value_53 = value_56[value_57];
    });
    value_55.on("end", function () {
      if (value_53 != "") items_5.push(value_53.split(","));
      resolve_2(items_5);
    });
    value_55.on("error", function (arg1_45) {
      reject_2(arg1_45);
    });
  });
};
exports.loadLines = function (arg1_46) {
  return new Promise(function (resolve_3, reject_3) {
    var items_6 = [];
    var value_58 = "";
    var value_59 = true;
    var value_60 = fs.createReadStream(arg1_46, {
      encoding: "utf8"
    });
    value_60.on("data", function (arg1_47) {
      var value_61, value_62;
      if (value_59) {
        arg1_47 = arg1_47.replace(/^\uFEFF/, "");
        value_59 = false;
      }
      value_61 = (value_58 + arg1_47).split("\n");
      for (value_62 = 0; value_62 < value_61.length - 1; value_62++) {
        if (value_61[value_62] != "") items_6.push(value_61[value_62]);
      }
      value_58 = value_61[value_62];
    });
    value_60.on("end", function () {
      if (value_58 != "") items_6.push(value_58);
      resolve_3(items_6);
    });
    value_60.on("error", function (arg1_48) {
      reject_3(arg1_48);
    });
  });
};
var requireAuth = exports.requireAuth = function () {
  var arguments_4 = arguments;
  return function (arg1_49, arg2_21, arg3_8) {
    if (arg2_21.locals.jwtAuthenticated) {
      if (IsPermitted(arguments_4, arg2_21.locals.jwtDecoded.Permissions.split(","))) {
        arg3_8();
      } else {
        arg2_21.status(401).send({
          error: "Unauthorized",
          details: "Insufficent permissions"
        });
      }
    } else if (arg2_21.locals.jwtMissing) {
      arg2_21.status(401).send({
        error: "Unauthorized",
        details: "Token required"
      });
    } else if (arg2_21.locals.jwtCantValidate) {
      arg2_21.status(500).send({
        error: "Unable to validate tokens, please wait until broker is fully initialized."
      });
    } else {
      arg2_21.status(401).send({
        error: "Unauthorized",
        details: "Expired or invalid token"
      });
    }
  };
};
var serveStatic = exports.serveStatic = function (rootDirectory) {
  return function (arg1_50, arg2_22, arg3_9) {
    if (arg1_50.method != "GET" && arg1_50.method != "HEAD") {
      arg3_9();
      return;
    }
    var value_63 = Path.join(rootDirectory, arg1_50.path);
    if (arg1_50.path == "/") {
      value_63 = Path.join(rootDirectory, "index.html");
    }
    var value_64 = null;
    fs.statAsync(value_63).then(function (value_64Arg) {
      value_64 = value_64Arg;
      arg2_22.setHeader("Content-Length", value_64.size);
      var value_65 = mime.lookup(value_63);
      var value_66 = mime.charsets.lookup(value_65);
      arg2_22.setHeader("Content-Type", value_65 + (value_66 ? "; charset=" + value_66 : ""));
      if (arg1_50.method == "HEAD") {
        arg2_22.end();
        return;
      }
      var value_67 = fs.createReadStream(value_63);
      value_67.pipe(arg2_22);
    }).catch(function (error_5) {
      if (value_64) {
        arg3_9(error_5);
      } else {
        arg3_9();
      }
    });
  };
};
var serveDeepLink = exports.serveDeepLink = function (filePath) {
  return function (arg1_51, arg2_23, arg3_10) {
    var value_68 = null;
    fs.statAsync(filePath).then(function (value_68Arg) {
      value_68 = value_68Arg;
      arg2_23.setHeader("Content-Length", value_68.size);
      var value_69 = mime.lookup(filePath);
      var value_70 = mime.charsets.lookup(value_69);
      arg2_23.setHeader("Content-Type", value_69 + (value_70 ? "; charset=" + value_70 : ""));
      if (arg1_51.method == "HEAD") {
        arg2_23.end();
        return;
      }
      var value_71 = fs.createReadStream(filePath);
      value_71.pipe(arg2_23);
    }).catch(function (error_6) {
      if (value_68) {
        arg3_10(error_6);
      } else {
        arg3_10();
      }
    });
  };
};
