// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var expat = require("node-expat");
const stats = require("./stats");
var obj = {};
var currentObject = {};
var currentValue = "";
var ancestors = [];
var ancestorNames = [];
var currentElementName = null;
var ignoringElementsUnder = null;
var options = {};
function startElement(elementName, attributes) {
  ancestorNames.push(elementName);
  currentValue = "";
  if (ignoringElementsUnder) {
    return;
  }
  if (options.excludeTags && !ignoringElementsUnder) {
    var value = ancestorNames[ancestorNames.length - 1];
    var value_2 = ancestorNames[ancestorNames.length - 2];
    var value_3 = options.excludeTags[value];
    if (typeof value_3 != "undefined") {
      if (value_3 == "" || value_3 == value_2) {
        ignoringElementsUnder = ancestorNames.join("/");
        return;
      }
    }
  }
  if (options.coerce) {
    if (options.coerceexcepttags) {
      Object.keys(attributes).forEach(function (arg1) {
        if (options.coerceexcepttags.indexOf(arg1) == -1) attributes[arg1] = coerce(attributes[arg1]);
      });
    } else {
      Object.keys(attributes).forEach(function (arg1_2) {
        if (arg1_2 != "name") attributes[arg1_2] = coerce(attributes[arg1_2]);
      });
    }
  }
  currentElementName = elementName;
  if (!((elementName in currentObject))) {
    if (options.alwaysArray && options.alwaysArray.indexOf(elementName) != -1) {
      currentObject[elementName] = [attributes];
    } else {
      currentObject[elementName] = attributes;
      try {
        if (elementName + "s" == ancestorNames[ancestorNames.length - 2]) {
          currentObject[elementName] = [attributes];
        }
      } catch (error) {}
    }
  } else if (!(currentObject[elementName] instanceof Array)) {
    var items = [currentObject[elementName]];
    items.push(attributes);
    currentObject[elementName] = items;
  } else {
    currentObject[elementName].push(attributes);
  }
  ancestors.push(currentObject);
  if (currentObject[elementName] instanceof Array) {
    currentObject = currentObject[elementName][currentObject[elementName].length - 1];
  } else {
    currentObject = currentObject[elementName];
  }
}
function text(content) {
  if (ignoringElementsUnder) {
    return;
  }
  currentValue = (currentValue || "") + content;
}
function endElement(elementName_2) {
  ancestorNames.pop();
  if (ignoringElementsUnder) {
    if (ancestorNames.join("/").indexOf(ignoringElementsUnder) != 0) {
      ignoringElementsUnder = null;
    }
    return;
  }
  if (typeof currentValue == "string" && currentElementName === elementName_2) {
    if (options.trim) {
      currentObject.$t = currentValue.trim();
    }
    if (options.sanitize) {
      currentObject.$t = sanitize(currentValue);
    }
    if (options.coerce) {
      if (elementName_2 == "name") currentObject.$t = currentValue; else if (elementName_2 == "param" && currentObject.name == "name") currentObject.$t = currentValue; else {
        if (options.coerceexcepttags) {
          if (options.coerceexcepttags.indexOf(elementName_2) == -1) currentObject.$t = coerce(currentValue); else currentObject.$t = currentValue;
        } else {
          if (elementName_2 == "static") {
            let value_5 = ancestors[ancestors.length - 1];
            if (value_5 && value_5.type == "STRING") {
              currentObject.$t = currentValue;
            } else if (value_5 && (value_5.type == "NUMBER" || value_5.type == "number")) {
              let number = Number(currentValue);
              if (!isNaN(number) && number + 1 != number) {
                currentObject.$t = number;
              } else currentObject.$t = currentValue;
            } else if (value_5 && value_5.type == "INT") {
              let number_2 = parseInt(currentValue);
              if (!isNaN(number_2) && number_2 + 1 != number_2) {
                currentObject.$t = number_2;
              } else currentObject.$t = currentValue;
            } else {
              let value_6 = JSON.stringify({
                ancestor: value_5,
                name: elementName_2,
                currentValue: currentValue,
                currentobject: currentObject
              });
              stats.sendJsonText("unknown_xml_ancestor", value_6, "o");
              currentObject.$t = coerce(currentValue);
            }
          } else if (elementName_2 == "param") {
            if (currentObject.hasOwnProperty("type")) {
              currentObject.$t = coerce(currentValue);
              if (currentObject.type == "ulong") currentObject.$t = Number(currentValue); else if (currentObject.type == "string") currentObject.$t = currentValue; else {
                let value_7 = JSON.stringify({
                  ancestors: ancestors,
                  name: elementName_2,
                  currentValue: currentValue,
                  currentobject: currentObject
                });
                stats.sendJsonText("unknown_xml_param_type", value_7, "o");
                currentObject.$t = coerce(currentValue);
              }
            } else {
              currentObject.$t = coerce(currentValue);
            }
          } else {
            currentObject.$t = coerce(currentValue);
          }
        }
      }
    }
  } else {
    if (!options.reversible) if (typeof currentObject == "object" && Object.keys(currentObject).length == 0) ancestors[ancestors.length - 1][elementName_2] = "";
  }
  var value_4 = ancestors.pop();
  if (!options.reversible) {
    if (Object.keys(currentObject).length == 1 && ("$t" in currentObject)) {
      if (value_4[elementName_2] instanceof Array) {
        value_4[elementName_2].push(value_4[elementName_2].pop().$t);
      } else {
        value_4[elementName_2] = currentObject.$t;
      }
    }
  }
  currentValue = "";
  currentObject = value_4;
}
const c4Hex = /^0[0-9a-fA-F]+/;
function coerce(input) {
  if (!options.coerce) {
    return input;
  }
  if (input == "") return input;
  if (input[0] === "0" && c4Hex.test(input)) return input;
  var number_3 = Number(input);
  if (!isNaN(number_3) && number_3 + 1 != number_3) {
    return number_3;
  }
  var value_8 = input.toLowerCase();
  if (value_8 == "true") {
    return true;
  }
  if (value_8 == "false") {
    return false;
  }
  return input;
}
var chars = {
  "<": "&lt;",
  ">": "&gt;",
  "(": "&#40;",
  ")": "&#41;",
  "#": "&#35;",
  "&": "&amp;",
  "\"": "&quot;",
  "'": "&apos;"
};
var translate_re = /[<>\(\)#&"']/g;
function sanitize(input_2) {
  if (typeof input_2 !== "string") {
    return input_2;
  }
  input_2 = input_2.replace(translate_re, function (arg1_3) {
    return chars[arg1_3];
  });
  return input_2;
}
module.exports = function (arg1_4, arg2) {
  var Parser_2 = new expat.Parser("UTF-8");
  Parser_2.on("startElement", startElement);
  Parser_2.on("text", text);
  Parser_2.on("endElement", endElement);
  obj = currentObject = {};
  ancestors = [];
  ancestorNames = [];
  ignoringElementsUnder = null;
  currentElementName = null;
  options = {
    object: false,
    reversible: false,
    coerce: true,
    sanitize: true,
    trim: true
  };
  for (var value_9 in arg2) {
    options[value_9] = arg2[value_9];
  }
  if (!Parser_2.parse(arg1_4)) {
    throw new Error("There are errors in your xml file: " + Parser_2.getError());
  }
  if (ancestorNames.length > 0) {
    throw new Error("Your xml is truncated.  The following elements are not closed: " + JSON.stringify(ancestorNames));
  }
  if (options.object) {
    return obj;
  }
  var value_10 = JSON.stringify(obj);
  value_10 = value_10.replace(/\u2028/g, "\\u2028").replace(/\u2029/g, "\\u2029");
  return value_10;
};
