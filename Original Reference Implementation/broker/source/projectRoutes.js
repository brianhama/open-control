// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var Promise = require("bluebird");
var Path = require("path");
var fs = Promise.promisifyAll(require("fs-extra"));
var sift = require("sift");
var request = require("request");
var router = require("express").Router();
var _ = require("lodash");
var async = require("async");
var config = require("./config");
var rh = require("./routeHelper.js");
var geocodeService = null;
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var directorStatus = null;
var dsdc;
var projectBackupTempDir = Path.join(config.get("brokerTempPath"), "project");
if (!String.prototype.format) {
  String.prototype.format = function () {
    var arguments_2 = arguments;
    return this.replace(/{(\d+)}/g, function (arg1, arg2) {
      return typeof arguments_2[arg2] != "undefined" ? arguments_2[arg2] : arg1;
    });
  };
}
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  directorStatus = require("./status");
  geocodeService = require("./geocodeWS.js");
  geocodeService.init();
  fs.removeSync(projectBackupTempDir);
  if (!dsdc) dsdc = Promise.promisify(director.sendDeviceCommand);
  setupRoutes();
  return router;
};
function setupRoutes() {
  router.get("/api/v1/properties", rh.parseQ, rh.requireAuth("/director-readonly"), function (req, res) {
    var fl_2 = req.locals.fl;
    var SUBSCRIPTIONCLIENT_2 = req.query.SUBSCRIPTIONCLIENT;
    if (SUBSCRIPTIONCLIENT_2) {
      var subscription = ev.addSubscription({
        route: req.path,
        url: req.originalUrl
      });
      var subscriptionId_2 = subscription.initSubscription(req);
      var value_5 = {};
      var value_6 = null;
      var callback = function () {
        logger.info("polling project props");
        callback_2();
        value_6 = setTimeout(callback, 10000);
      };
      var callback_2 = function () {
        helper_5(function (value_5Arg) {
          var value_7 = {};
          _.each(value_5Arg, function (arg1_2, arg2_2) {
            if (value_5[arg2_2] != arg1_2) {
              value_7[arg2_2] = arg1_2;
            }
          });
          if (fl_2 && Array.isArray(fl_2) && fl_2.length > 0) value_7 = _.pick(value_7, fl_2);
          if (Object.keys(value_7).length > 0) subscription.emitToClient(value_7);
          value_5 = value_5Arg;
        });
      };
      callback_2();
      subscription.addEvent("bProjectParsedByBroker");
      subscription.addEvent("bLocaleChanged");
      subscription.addEvent({
        OnSystemEvent: "OnProjectPropertyChanged"
      });
      subscription.on("bProjectParsedByBroker", function (arg1_3) {
        logger.info("ProjectChanged, comparing properties...");
        callback_2();
      });
      subscription.on("OnProjectPropertyChanged", function (arg1_4) {
        logger.info("ProjectProperty changed ");
        callback_2();
      });
      subscription.on("bLocaleChanged", function (arg1_5) {
        logger.info("ProjectProperty locale changed");
        callback_2();
      });
      subscription.on("start", function () {
        helper_5(function (value_5Arg_2) {
          value_5 = value_5Arg_2;
          if (!fl_2 || fl_2.length == 0) subscription.emitToClient(value_5Arg_2); else subscription.emitToClient(_.pick(value_5Arg_2, fl_2));
        });
        director.getVersionInfo(function (arg1_6) {
          var value_8 = arg1_6.Director.version.split(".");
          if (value_8[0] == "2") {
            value_6 = setTimeout(callback, 10000);
          }
        });
      });
      subscription.on("end", function () {
        logger.info("Ending project props polling timer");
        clearTimeout(value_6);
      });
      subscription.init(SUBSCRIPTIONCLIENT_2);
      res.send({
        subscriptionId: subscriptionId_2
      });
    } else {
      helper_5(function (arg1_7) {
        if (!fl_2 || fl_2.length == 0) res.send(arg1_7); else res.send(_.pick(arg1_7, fl_2));
      });
    }
  });
  router.get("/api/v1/properties/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  var value = "<project_info> \n\t\t<tab name=\"System Owner\" position=\"FIRST\"> \n\t\t\t<entry default=\"\" name=\"Name\" type=\"STRING\">{0}</entry> \n\t\t\t<entry default=\"\" name=\"Address\" type=\"STRING\">{1}</entry> \n\t\t\t<entry default=\"\" name=\"Phone\" type=\"STRING\">{2}</entry> \n\t\t\t<entry default=\"\" name=\"Email\" type=\"STRING\">{3}</entry> \n\t\t</tab> \n\t\t<tab name=\"Dealer\" position=\"FIRST\"> \n\t\t\t<entry default=\"\" name=\"Name\" type=\"STRING\">{4}</entry> \n\t\t\t<entry default=\"\" name=\"Address\" type=\"STRING\">{5}</entry> \n\t\t\t<entry default=\"\" name=\"Phone\" type=\"STRING\">{6}</entry> \n\t\t\t<entry default=\"\" name=\"Email\" type=\"STRING\">{7}</entry> \n\t\t\t<entry default=\"\" name=\"Primary Contact\" type=\"STRING\">{8}</entry> \n\t\t\t<entry default=\"\" name=\"Lead Installer\" type=\"STRING\">{9}</entry> \n\t\t\t<entry default=\"\" name=\"Original Install Date\" type=\"STRING\">{10}</entry> \n\t\t\t<entry default=\"\" name=\"Date of Last Update\" type=\"STRING\">{11}</entry> \n\t\t</tab>\n\t\t<tab name=\"Installation Notes\" position=\"LAST\">\n\t\t\t<entry default=\"\" name=\"Notes\" type=\"TEXT\">{12}</entry>\n\t\t</tab>\n\t</project_info>";
  function helper(arg1_8, arg2_3) {
    _.each(arg1_8, function (arg1_9, arg2_4) {
      if (!arg2_3.includes(arg2_4)) {
        arg1_8[arg2_4] = _.escape(arg1_9);
      }
    });
    var arg1_8_2 = arg1_8;
    return value.format(arg1_8_2.systemOwnerName, arg1_8_2.systemOwnerAddress, arg1_8_2.systemOwnerPhone, arg1_8_2.systemOwnerEmail, arg1_8_2.dealerName, arg1_8_2.dealerAddress, arg1_8_2.dealerPhone, arg1_8_2.dealerEmail, arg1_8_2.dealerPrimaryContact, arg1_8_2.dealerLeadInstaller, arg1_8_2.dealerOriginalInstallDate, arg1_8_2.dealerDateOfLastUpdate, arg1_8_2.installationNotes);
  }
  function helper_2(arg1_10) {
    var value_9 = "";
    var items_2 = _.filter(items, {
      group: "EditItemData"
    });
    _.each(items_2, function (arg1_11, arg2_5) {
      var xmlkey_2 = arg1_11.xmlkey;
      var value_10 = arg1_10[arg1_11.key];
      if (value_10 == null || value_10 == "") value_9 += "<" + xmlkey_2 + "/>\n"; else value_9 += "<" + xmlkey_2 + ">" + _.escape(value_10) + "</" + xmlkey_2 + ">\n";
    });
    const items_3 = items.filter(arg1_12 => arg1_12.setter !== "EditItemData").map(arg1_13 => arg1_13.key);
    value_9 += helper(arg1_10, items_3);
    return value_9;
  }
  function helper_3(arg1_14, arg2_6, arg3) {
    var value_11 = null;
    if (!arg1_14 || !arg1_14.tab) return null;
    _.each(arg1_14.tab, function (arg1_15, arg2_7) {
      if (arg1_15.name == arg2_6) _.each(arg1_15.entry, function (arg1_16, arg2_8) {
        if (arg1_16.name == arg3) {
          if (typeof arg1_16.$t != "undefined") value_11 = arg1_16.$t; else value_11 = null;
        }
      });
    });
    return value_11;
  }
  function helper_4(arg1_17, arg2_9) {
    var value_12 = null;
    if (!arg1_17) return null;
    for (let value_13 in arg1_17) {
      if (value_13 == arg2_9) {
        if (typeof arg1_17[value_13] != "undefined") value_12 = arg1_17[value_13]; else value_12 = null;
      }
    }
    return value_12;
  }
  function helper_5(arg1_18) {
    var value_14 = {};
    director.getProjectItem(function () {
      value_14.name = director.ProjectName;
      _.each(director.LocaleInfo, function (arg1_19, arg2_10) {
        var value_15 = _.find(items, {
          xmlkey: arg2_10
        });
        if (value_15 && arg2_10 != "SetLocale") value_14[value_15.key] = arg1_19;
      });
      value_14.timezone = director.Timezone;
      value_14.time = "";
      value_14.date = "";
      async.parallel([function (arg1_20) {
        _.each(director.ProjectProperties, function (arg1_21, arg2_11) {
          var value_16 = _.find(items, {
            xmlkey: arg2_11
          });
          if (value_16 && arg2_11 != "project_info") value_14[value_16.key] = arg1_21; else if (arg2_11 == "project_info") {
            var items_4 = _.filter(items, {
              group: "projectInfo"
            });
            var arg1_21_2 = arg1_21;
            _.each(items_4, function (arg1_22, arg2_12) {
              value_14[arg1_22.key] = helper_3(arg1_21_2, arg1_22.tab, arg1_22.name);
            });
          } else if (arg2_11 == "geo") {
            var items_5 = _.filter(items, {
              group: "geo"
            });
            var arg1_21_3 = arg1_21;
            for (let value_17 of items_5) {
              value_14[value_17.key] = helper_4(arg1_21_3, value_17.name);
            }
          } else logger.warn("Unknown property in ProjectProperties.", arg2_11);
        });
        arg1_20();
      }, function (arg1_23) {
        sysman.Request("time", function (arg1_24, arg2_13) {
          if (arg1_24) {
            value_14.time = "";
          } else {
            var value_18 = arg2_13.split(/\n/)[0];
            value_14.time = value_18;
          }
          arg1_23();
        });
      }, function (arg1_25) {
        sysman.Request("date", function (arg1_26, arg2_14) {
          if (arg1_26) {
            value_14.date = "";
          } else {
            var value_19 = arg2_14.split(/\n/)[0];
            value_14.date = value_19;
          }
          arg1_25();
        });
      }], function (arg1_27, arg2_15) {
        arg1_18(value_14);
      });
    });
  }
  var items = [{
    key: "name",
    setter: "EditItemName",
    group: "EditItemName",
    xmlkey: "name"
  }, {
    key: "projectVersion",
    setter: "",
    group: "",
    xmlkey: "project_version"
  }, {
    key: "zipcode",
    setter: "SetZipcode",
    group: "Zipcode",
    xmlkey: "zipcode"
  }, {
    key: "secureConnectionsOnly",
    setter: "SetSSLOnly",
    group: "EditItemData",
    xmlkey: "sslonly"
  }, {
    key: "uuid",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "uuid"
  }, {
    key: "geoCountryCode",
    setter: "",
    group: "geo",
    name: "country_code"
  }, {
    key: "geoCountryName",
    setter: "",
    group: "geo",
    name: "country_name"
  }, {
    key: "largeImage",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "large_image"
  }, {
    key: "smallImage",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "small_image"
  }, {
    key: "useDlna",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "useDlna"
  }, {
    key: "latitude",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "latitude"
  }, {
    key: "longitude",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "longitude"
  }, {
    key: "countryNameCode",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "country_code"
  }, {
    key: "countryName",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "country_name"
  }, {
    key: "cityName",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "city_name"
  }, {
    key: "cidrRules",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "cidr_rules"
  }, {
    key: "use24HourClock",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "use_24hour_clock"
  }, {
    key: "scale",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "scale"
  }, {
    key: "pushSettingsFromProject",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "push_settings"
  }, {
    key: "topOnColor",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "top_on"
  }, {
    key: "topOffColor",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "top_off"
  }, {
    key: "bottomOnColor",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "bottom_on"
  }, {
    key: "bottomOffColor",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "bottom_off"
  }, {
    key: "toggleOnColor",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "toggle_on"
  }, {
    key: "toggleOffColor",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "toggle_off"
  }, {
    key: "backlightColor",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "backlight"
  }, {
    key: "dinRailC4Panel",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "din_rail_c4_panel"
  }, {
    key: "dinRailArcFault",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "din_rail_arc_fault"
  }, {
    key: "customColors",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "custom_colors"
  }, {
    key: "nominalVoltage",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "nominal_voltage"
  }, {
    key: "keycapFinish",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "keycap_finish"
  }, {
    key: "textSize",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "text_size"
  }, {
    key: "textAlignment",
    setter: "EditItemData",
    group: "EditItemData",
    xmlkey: "text_alignment"
  }, {
    key: "systemOwnerName",
    setter: "EditItemData",
    group: "projectInfo",
    tab: "System Owner",
    name: "Name",
    xmlkey: "0"
  }, {
    key: "systemOwnerAddress",
    setter: "EditItemData",
    group: "projectInfo",
    tab: "System Owner",
    name: "Address",
    xmlkey: "1"
  }, {
    key: "systemOwnerPhone",
    setter: "EditItemData",
    group: "projectInfo",
    tab: "System Owner",
    name: "Phone",
    xmlkey: "2"
  }, {
    key: "systemOwnerEmail",
    setter: "EditItemData",
    group: "projectInfo",
    tab: "System Owner",
    name: "Email",
    xmlkey: "3"
  }, {
    key: "dealerName",
    setter: "EditItemData",
    group: "projectInfo",
    tab: "Dealer",
    name: "Name",
    xmlkey: "4"
  }, {
    key: "dealerAddress",
    setter: "EditItemData",
    group: "projectInfo",
    tab: "Dealer",
    name: "Address",
    xmlkey: "5"
  }, {
    key: "dealerPhone",
    setter: "EditItemData",
    group: "projectInfo",
    tab: "Dealer",
    name: "Phone",
    xmlkey: "6"
  }, {
    key: "dealerEmail",
    setter: "EditItemData",
    group: "projectInfo",
    tab: "Dealer",
    name: "Email",
    xmlkey: "7"
  }, {
    key: "dealerPrimaryContact",
    setter: "EditItemData",
    group: "projectInfo",
    tab: "Dealer",
    name: "Primary Contact",
    xmlkey: "8"
  }, {
    key: "dealerLeadInstaller",
    setter: "EditItemData",
    group: "projectInfo",
    tab: "Dealer",
    name: "Lead Installer",
    xmlkey: "9"
  }, {
    key: "dealerOriginalInstallDate",
    setter: "EditItemData",
    group: "projectInfo",
    tab: "Dealer",
    name: "Original Install Date",
    xmlkey: "10"
  }, {
    key: "dealerDateOfLastUpdate",
    setter: "EditItemData",
    group: "projectInfo",
    tab: "Dealer",
    name: "Date of Last Update",
    xmlkey: "11"
  }, {
    key: "installationNotes",
    setter: "EditItemData",
    group: "projectInfo",
    tab: "Installation Notes",
    name: "Notes",
    xmlkey: "12"
  }, {
    key: "date",
    setter: "SetDate",
    group: "Date",
    xmlkey: "date"
  }, {
    key: "time",
    setter: "SetTime",
    group: "Time",
    xmlkey: "time"
  }, {
    key: "timezone",
    setter: "SetTimezone",
    group: "Timezone",
    xmlkey: "timezone"
  }, {
    key: "locale",
    setter: "SetLocale",
    group: "Locale",
    xmlkey: "locale"
  }, {
    key: "secondaryLocale",
    setter: "SetLocale",
    group: "Locale",
    xmlkey: "secondary_locale"
  }];
  router.put("/api/v1/properties", rh.requireAuth("/director"), function (req_2, res_2) {
    helper_5(function (arg1_28) {
      var value_20 = {};
      _.each(req_2.body, function (arg1_29, arg2_16) {
        arg1_28[arg2_16] = arg1_29;
        var value_21 = _.find(items, {
          key: arg2_16
        });
        if (value_21) {
          value_20[value_21.setter] = true;
        }
      });
      async.series([function (arg1_30) {
        if (value_20.EditItemData) {
          var value_22 = helper_2(arg1_28);
          director.editItemData(director.SystemRoot, value_22, function (arg1_31, arg2_17) {
            if (arg1_31) {
              arg1_30(arg1_31.message);
              return;
            }
            logger.info("Sent Project Props update.");
            arg1_30(null, "Item Data");
          });
        } else arg1_30();
      }, function (arg1_32) {
        if (value_20.EditItemName) {
          director.sendCommand("EditItemName", {
            iditem: director.SystemRoot,
            name: arg1_28.name
          }, false, function (arg1_33, arg2_18) {
            if (arg1_33) {
              arg1_32(arg1_33.message);
              return;
            }
            logger.info("Sent change project name command.", arg2_18);
            arg1_32(null, "Project Name");
          });
        } else arg1_32();
      }, function (arg1_34) {
        if (value_20.SetSSLOnly) {
          director.sendCommand("SetSSLOnly", {
            sslonly: arg1_28.secureConnectionsOnly
          }, true, function (arg1_35, arg2_19) {
            if (arg1_35) {
              arg1_34(arg1_35.message);
              return;
            }
            logger.info("Sent sslonly command.");
            arg1_34(null, "Set SSL Only");
          });
        } else arg1_34();
      }, function (arg1_36) {
        if (value_20.SetDate) {
          director.sendCommand("SetDate", {
            date: arg1_28.date
          }, true, function (arg1_37, arg2_20) {
            if (arg1_37) {
              arg1_36(arg1_37.message);
              return;
            }
            logger.info("Sent SetDate command.");
            arg1_36(null, "Set Date");
          });
        } else arg1_36();
      }, function (arg1_38) {
        if (value_20.SetTime) {
          director.sendCommand("SetTime", {
            time: arg1_28.time
          }, true, function (arg1_39, arg2_21) {
            if (arg1_39) {
              arg1_38(arg1_39.message);
              return;
            }
            logger.info("Sent SetTime command.");
            arg1_38(null, "Set Time");
          });
        } else arg1_38();
      }, function (arg1_40) {
        if (value_20.SetZipcode) {
          director.sendCommand("SetZipcode", {
            zipcode: arg1_28.zipcode
          }, true, function (arg1_41, arg2_22) {
            if (arg1_41) {
              arg1_40(arg1_41.message);
              return;
            }
            logger.info("Sent SetZipcode command.");
            arg1_40(null, "Set Zipcode");
          });
        } else arg1_40();
      }], function (arg1_42, arg2_23) {
        if (arg1_42) {
          res_2.status(400).send({
            error: arg1_42
          });
          return;
        }
        var items_6 = [];
        _.each(arg2_23, function (arg1_43) {
          if (arg1_43 != null) items_6.push(arg1_43);
        });
        res_2.send({
          result: "updated",
          details: items_6
        });
      });
    });
  });
  function helper_6(arg1_44, arg2_24, arg3_2) {
    var locale_2 = arg1_44.locale;
    var secondaryLocale_2 = arg1_44.secondaryLocale;
    if (typeof secondaryLocale_2 == "undefined") secondaryLocale_2 = director.LocaleInfo.secondary_locale;
    if (typeof locale_2 == "undefined") locale_2 = director.LocaleInfo.locale;
    if (locale_2 == director.LocaleInfo.locale && secondaryLocale_2 == director.LocaleInfo.secondary_locale) {
      arg3_2({
        error: "No changes to locale detected.  Doing nothing."
      });
      return;
    }
    director.getLocales(function (arg1_45) {
      var value_23 = _.find(arg1_45, {
        LanguageLocale: locale_2
      });
      var value_24 = _.find(arg1_45, {
        LanguageLocale: secondaryLocale_2
      });
      if (!value_23) {
        arg3_2({
          error: "Invalid primary locale provided."
        });
        return;
      }
      if (value_23.SR250SupportLevel > 2 && !value_24) {
        arg3_2({
          error: "Invalid locale provided. Must specify secondaryLocale if primary locale has SR250SupportLevel<3"
        });
        return;
      }
      if (value_23.SR250SupportLevel > 2 && value_24.SR250SupportLevel > 2) {
        arg3_2({
          error: "Invalid locale provided. Must specify secondaryLocale with SR250SupportLevel<3 if primary locale has SR250SupportLevel<3"
        });
        return;
      }
      arg2_24(value_23, value_24);
    }, arg3_2);
  }
  router.post("/api/v1/properties", rh.requireAuth("/director"), function (req_3, res_3) {
    helper_5(function (arg1_46) {
      var value_25 = {};
      var value_26 = {};
      _.each(req_3.body, function (arg1_47, arg2_25) {
        value_25[arg2_25] = arg1_47;
        var value_27 = _.find(items, {
          key: arg2_25
        });
        if (value_27) {
          value_26[value_27.setter] = true;
        }
      });
      if (value_26.SetTimezone) {
        logger.info("sending SetTimezone");
        director.sendCommand("SetTimezone", {
          Timezone: value_25.timezone
        }, true, function (arg1_48, arg2_26) {
          logger.info("Sent SetTimezone command.");
          res_3.send({});
        });
      }
      if (value_26.SetLocale) {
        helper_6(value_25, function (arg1_49, arg2_27) {
          director.sendCommand("SetLocale", {
            locale: arg1_49.LanguageLocale,
            secondary_locale: arg2_27.LanguageLocale,
            encoding: arg2_27.SR250Encoding
          }, true, function (arg1_50, arg2_28) {
            logger.info("Sent setLocale command.");
            logger.info("***TESTING> if this fails, you need to ssh to controller and manage_urls put updatemanager.update_url http://services.control4.com/Updates2x-external/v2_0/Updates.asmx");
            res_3.send({});
          });
        }, function (arg1_51) {
          res_3.status(400).send({
            error: arg1_51
          });
        });
      }
    });
  });
  router.get("/api/v1/properties/supported_timezones", rh.requireAuth("/director-readonly"), function (req_4, res_4) {
    sysman.Request("timezones", function (arg1_52, arg2_29) {
      var value_28 = arg2_29.split(/\n/);
      value_28.splice(value_28.length - 1, 1);
      res_4.send(value_28);
    });
  });
  router.get("/api/v1/properties/supported_locales", rh.parseQ, rh.requireAuth("/director-readonly"), function (req_5, res_5) {
    var fl_3 = req_5.locals.fl;
    director.getLocales(function (arg1_53) {
      var items_7 = [];
      if (fl_3 && Array.isArray(fl_3) && fl_3.length > 0) _.each(arg1_53, function (arg1_54) {
        items_7.push(_.pick(arg1_54, fl_3));
      }); else items_7 = arg1_53;
      res_5.send(items_7);
    }, function (arg1_55) {
      throw new Error(JSON.stringify(arg1_55));
    });
  });
  var value_2 = {
    "200": {
      const: "G_GEO_SUCCESS",
      code: 200,
      desc: "No errors occurred; the address was successfully parsed and its geocode has been returned."
    },
    "400": {
      const: "G_GEO_BAD_REQUEST",
      code: 400,
      desc: "A directions request could not be successfully parsed. For example, the request may have been rejected if it contained more than the maximum number of waypoints allowed."
    },
    "500": {
      const: "G_GEO_SERVER_ERROR",
      code: 500,
      desc: "A geocoding, directions or maximum zoom level request could not be successfully processed, yet the exact reason for the failure is not known."
    },
    "601": {
      const: "G_GEO_MISSING_QUERY",
      code: 601,
      desc: "The HTTP q parameter was either missing or had no value. For geocoding requests, this means that an empty address was specified as input. For directions requests, this means that no query was specified in the input."
    },
    "602": {
      const: "G_GEO_UNKNOWN_ADDRESS",
      code: 602,
      desc: "No corresponding geographic location could be found for the specified address. This may be due to the fact that the address is relatively new, or it may be incorrect."
    }
  };
  router.get("/api/v1/properties/geocode", rh.requireAuth("/director-readonly"), function (req_6, res_6) {
    var value_29 = "";
    if (req_6.query.hasOwnProperty("LOCATION")) {
      value_29 = req_6.query.LOCATION;
      geocodeService.createClient(function (arg1_56, arg2_30) {
        if (arg1_56) {
          res_6.status(500).send({
            error: arg1_56
          });
          return;
        }
        arg2_30.FindLocation({
          location: value_29
        }, function (arg1_57, arg2_31) {
          if (arg1_57) {
            res_6.status(500).send({
              error: "Error getting geocode: " + arg1_57.message,
              details: arg1_57.stack
            });
            return;
          }
          var FindLocationResult_2 = arg2_31.FindLocationResult;
          var value_30 = rh.parser.toJson(FindLocationResult_2, {
            sanitize: false,
            object: true
          });
          var code_2 = value_30.kml.Response.Status.code;
          if (code_2 != 200) {
            var value_31 = value_2[String(code_2)];
            if (value_31) res_6.status(400).send({
              error: "geocode bad request " + value_31.const,
              details: value_31.desc
            }); else res_6.status(400).send({
              error: "geocode bad request (" + code_2 + ")",
              details: "https://developers.google.com/maps/documentation/javascript/v2/reference?csw=1#GGeoStatusCode.G_GEO_SUCCESS"
            });
            return;
          }
          var Placemark_2 = value_30.kml.Response.Placemark;
          if (!_.isArray(Placemark_2)) Placemark_2 = [Placemark_2];
          var items_8 = [];
          _.each(Placemark_2, function (arg1_58) {
            var value_32 = arg1_58.Point.coordinates.split(/,/);
            items_8.push({
              address: arg1_58.address,
              countryNameCode: arg1_58.AddressDetails.Country.CountryNameCode,
              countryName: arg1_58.AddressDetails.Country.CountryName,
              latitude: value_32[1],
              longitude: value_32[0]
            });
          });
          res_6.send(items_8);
        });
      });
    } else {
      res_6.status(400).send({
        error: "Must supply location query string parameter."
      });
    }
  });
  router.put("/api/v1/checkin", rh.requireAuth("/director-readonly"), function (req_7, res_7) {
    var value_33 = "<c4soap name=\"SendToDevice\" session=\"0\" operation=\"RWX\" category=\"composer\" async=\"False\"><param name=\"iddevice\" type=\"number\">100117</param><param name=\"data\" type=\"string\"><devicecommand owneridtype=\"\" owneriditem=\"-1\"><command>CheckIn</command><params></params></devicecommand></param></c4soap>";
    var value_34 = director.onDataToUIWithTimeout(100117, function (arg1_59) {
      if (arg1_59.iddevice != 100117) return;
      if (arg1_59.data && arg1_59.data.GetState) {
        res_7.send(arg1_59.data.GetState);
        value_34({
          clear: true,
          removeListener: true
        });
      }
    }, function (arg1_60) {
      res_7.status(400).send({
        error: "Error checkin status (" + arg1_60 + ")"
      });
    }, 10000);
    director.c4soap(value_33, function (arg1_61, arg2_32) {
      if (arg1_61) {
        value_34({
          clear: true,
          removeListener: true
        });
        res_7.status(500).send({
          error: arg1_61
        });
        logger.warn("Exception calling checkin: ", arg1_61);
        return;
      }
      var value_35 = rh.parser.toJson(arg2_32, {
        sanitize: false,
        object: true
      });
      var fail_2 = value_35.c4soap.fail;
      if (fail_2) {
        value_34({
          clear: true,
          removeListener: true
        });
        res_7.status(400).send({
          error: fail_2
        });
      }
    });
  });
  router.get("/api/v1/registration", rh.requireAuth("/director-readonly"), function (req_8, res_8) {
    var value_36 = "";
    var value_37 = "<c4soap name=\"SendToDeviceAsync\" session=\"0\" operation=\"RWX\" category=\"composer\" async=\"True\"><param name=\"iddevice\" type=\"number\">100117</param><param name=\"data\" type=\"string\"><devicecommand owneridtype=\"\" owneriditem=\"-1\"><command>GetState</command><params></params></devicecommand></param></c4soap>";
    var items_9 = [];
    var value_38 = director.onDataToUIWithTimeout(100117, function (arg1_62) {
      if (arg1_62.iddevice != 100117) return;
      if (arg1_62.data && arg1_62.data.GetState) {
        res_8.send(arg1_62.data.GetState);
        value_38({
          clear: true,
          removeListener: true
        });
      }
    }, function (arg1_63) {
      res_8.status(400).send({
        error: "Error getting registration status (" + arg1_63 + ")"
      });
    }, 10000);
    director.c4soap(value_37, function (arg1_64, arg2_33) {
      if (arg1_64) {
        value_38({
          clear: true,
          removeListener: true
        });
        logger.warn("Exception registering controller: ", arg1_64);
        return;
      }
    });
  });
  router.delete("/api/v1/registration", rh.requireAuth("/director"), function (req_9, res_9) {
    logger.debug("Unregister controller: ", req_9.body.register, " key: ", req_9.body.key);
    var value_39 = "<c4soap name=\"SendToDevice\"  async=\"False\"><param name=\"iddevice\" type=\"number\">100117</param><param name=\"data\" type=\"string\"><devicecommand owneridtype=\"\" owneriditem=\"-1\"><command>RemoveCert</command><params></params></devicecommand></param></c4soap>";
    var items_10 = [];
    var value_40 = director.onDataToUIWithTimeout(100117, function (arg1_65) {
      if (arg1_65.iddevice != 100117) return;
      if (arg1_65.data) {
        if (arg1_65.data.Status) items_10.push(arg1_65.data.Status); else if (arg1_65.data.GetState && arg1_65.data.GetState.Status) items_10.push(arg1_65.data.GetState.Status);
      }
      if (arg1_65.data.GetState) {
        if (arg1_65.data.GetState.Status == "Credentials revoked.") {
          res_9.send(items_10);
          value_40({
            clear: true,
            removeListener: true
          });
          return;
        }
      }
    }, function () {
      res_9.status(400).send({
        error: "Timed out waiting unregistration."
      });
    }, 30000);
    director.c4soap(value_39, function (arg1_66, arg2_34) {
      if (arg1_66) {
        res_9.status(500).send({
          error: arg1_66
        });
        logger.warn("Exception unregistering controller: ", arg1_66);
        return;
      }
    });
  });
  router.post("/api/v1/registration", rh.requireAuth("/director"), function (req_10, res_10) {
    const regCode_2 = req_10.body.regCode;
    const systemUuid_2 = req_10.body.systemUuid;
    logger.debug("Register controller - regCode: " + regCode_2 + ", systemUuid: " + systemUuid_2);
    if (typeof regCode_2 === "undefined") {
      return res_10.status(400).send({
        error: "No Registration Code provided"
      });
    }
    const value_42 = "<c4soap name=\"SendToDevice\" async=\"False\"><param name=\"iddevice\" type=\"number\">100117</param><param name=\"data\" type=\"string\"><devicecommand owneridtype=\"\" owneriditem=\"-1\"><command>GenerateCert</command><params><param><name>Key</name><value type=\"STRING\"><static>" + regCode_2 + "</static></value></param></params></devicecommand></param></c4soap>";
    var items_11 = [];
    var value_41 = director.onDataToUIWithTimeout(100117, function (arg1_67) {
      if (arg1_67.iddevice != 100117) return;
      if (arg1_67.data) {
        if (arg1_67.data.Status) items_11.push(arg1_67.data.Status); else if (arg1_67.data.GetState && arg1_67.data.GetState.Status) items_11.push(arg1_67.data.GetState.Status);
      }
      if (arg1_67.data.GetState) {
        if (arg1_67.data.GetState.Status == "Check in successful") {
          value_41({
            clear: true,
            removeListener: true
          });
          res_10.send(items_11);
          return;
        }
      }
      if (arg1_67.data.Status && arg1_67.data.Status == "Check in successful") {
        value_41({
          clear: true,
          removeListener: true
        });
        res_10.send(items_11);
        return;
      }
    }, function (arg1_68) {
      res_10.status(400).send({
        error: "Error waiting for registration (" + arg1_68 + ")"
      });
    }, 20000);
    director.c4soap(value_42, function (arg1_69, arg2_35) {
      if (arg1_69) {
        logger.warn("Exception registering controller: ", arg1_69);
        value_41({
          clear: true,
          removeListener: true
        });
        res_10.status(500).send({
          error: arg1_69
        });
        return;
      } else {
        if (systemUuid_2) {
          const value_43 = "<c4soap name=\"SetSystemUUID\" async=\"False\" seq=\"8\"><param name=\"system_uuid\" type=\"string\">" + systemUuid_2 + "</param></c4soap>";
          director.c4soap(value_43, function (arg1_70, arg2_36) {
            if (arg1_70) {
              logger.warn("Exception setting sysmem uuid: ", arg1_70);
            }
          });
        }
      }
    });
  });
  router.post("/api/v1/refresh_navigators", rh.requireAuth("/director-readonly"), function (req_11, res_11) {
    director.sendCommand("PIP", {}, false, function (arg1_71, arg2_37) {
      res_11.send({});
    });
  });
  function helper_7(arg1_72) {
    return fs.readdirAsync(arg1_72).map(function (arg1_73) {
      if (arg1_73) {
        var value_44 = Path.join(arg1_72, arg1_73);
        return Promise.props({
          path: value_44,
          stat: fs.statAsync(value_44)
        });
      }
    }).then(_.flatten);
  }
  function helper_8(arg1_74, arg2_38, arg3_3, arg4) {
    return new Promise(function (resolve_2, reject_2) {
      var value_45 = {
        url: "https://content.dropboxapi.com/2/files/upload",
        headers: {
          Authorization: "Bearer " + arg1_74,
          "Dropbox-API-Arg": JSON.stringify({
            path: arg3_3,
            autorename: true
          }),
          "content-type": "application/octet-stream"
        }
      };
      var value_46 = fs.statSync(arg2_38);
      var size_2 = value_46.size;
      value_45.headers["Content-Length"] = size_2;
      var value_47 = 0;
      fs.createReadStream(arg2_38).on("data", function (arg1_75) {
        if (arg4 && typeof arg4 == "function") {
          value_47 = value_47 + arg1_75.length;
          arg4(100 * (value_47 / size_2));
        }
      }).pipe(request.post(value_45)).on("response", function (arg1_76) {
        arg1_76.setEncoding("utf8");
        var value_48 = "";
        arg1_76.on("data", function (value_48Arg) {
          value_48 += value_48Arg;
        });
        arg1_76.on("end", function () {
          logger.info("Dropbox upload result:", value_48);
          resolve_2();
        });
      });
    });
  }
  function helper_9(arg1_77, arg2_39, arg3_4) {
    logger.info("uploading to ", arg1_77, " path ", arg2_39);
    return new Promise(function (resolve_3, reject_3) {
      var value_49 = {
        url: arg1_77,
        headers: {
          Accept: "",
          "Content-Type": ""
        }
      };
      var value_50 = fs.statSync(arg2_39);
      var size_3 = value_50.size;
      value_49.headers["Content-Length"] = size_3;
      var value_51 = 0;
      fs.createReadStream(arg2_39).pipe(request.put(value_49).on("data", function (arg1_78) {
        if (arg3_4 && typeof arg3_4 == "function") {
          value_51 = value_51 + arg1_78.length;
          arg3_4(100 * (value_51 / size_3));
        }
      })).on("response", function (arg1_79) {
        arg1_79.setEncoding("utf8");
        var value_52 = "";
        arg1_79.on("data", function (value_52Arg) {
          value_52 += value_52Arg;
        });
        arg1_79.on("end", function () {
          logger.info("Network upload result:", value_52);
          resolve_3();
        });
      });
    });
  }
  var value_3 = Path.join(config.get("brokerTempPath"), "projectupload");
  fs.removeSync(value_3);
  fs.ensureDirSync(value_3);
  router.post("/api/v1/project", rh.requireAuth("/director"), function (req_12, res_12) {
    var value_53;
    var value_54;
    if (req_12.headers["broker-api-args"]) {
      value_54 = JSON.parse(req_12.headers["broker-api-args"]);
      value_54.DELETE_FILE_WHEN_DONE = true;
      value_53 = value_54.command;
      value_54.stream = req_12;
      value_54.path = Path.join(value_3, _.guid() + ".c4p");
      setTimeout(function () {
        logger.info("Ensure uploaded project is cleaned up.");
        fs.removeSync(value_54.path);
      }, 10 * 60 * 1000);
    } else {
      value_53 = req_12.body.command;
      value_54 = req_12.body;
    }
    if (!value_54.backupAgentTimeout) {
      value_54.backupAgentTimeout = 10 * 60 * 1000;
    }
    if (!value_53) {
      return res_12.status(400).send({
        error: "No command"
      });
    }
    req_12.once("close", function (arg1_80) {
      value_54.cancelRequest = true;
    });
    if (!value_54.stream) {
      if (!value_54.path) {
        if (value_54.dropbox_token) {
          value_54.path = "/Control4/Projects/project.c4p";
        } else {
          value_54.path = Path.join(value_3, "project.c4p");
        }
      }
      value_54.upload_path = value_54.upload_path;
      value_54.download_path = value_54.download_path;
    }
    if (value_53 == "backup") {
      if (value_54.stream) value_54.stream = res_12;
      helper_10(value_54).then(function () {
        if (!value_54.stream) {
          res_12.send({
            result: "success"
          });
        }
      }).catch(function (error_2) {
        res_12.status(400).send({
          error: error_2
        });
      });
    } else if (value_53 == "restore") {
      if (value_54.stream) value_54.stream = req_12;
      helper_12(value_54, function (arg1_81, arg2_40) {
        if (arg1_81) {
          let value_55 = rh.onWithTimeout(director, "bProjectParsedByBroker", function (arg1_82) {
            value_55({
              clear: true,
              removeListener: true
            });
            value_55 = null;
            res_12.send({
              result: "success"
            });
          }, function (arg1_83) {
            logger.error("Project restored, but we timed out waiting to parse the project");
            value_55({
              clear: true,
              removeListener: true
            });
            value_55 = null;
          }, 10 * 60 * 1000);
        } else if (arg2_40) {
          res_12.status(400).send({
            error: arg2_40
          });
        }
      });
    }
  });
  function helper_10(arg1_84) {
    var path_2 = arg1_84.path;
    if (arg1_84.dropbox_token || arg1_84.download_path) path_2 = Path.join(value_3, "project.c4p");
    var value_56 = null;
    var value_57 = null;
    var value_58 = null;
    var value_59 = null;
    var value_60 = 0;
    var value_61 = 50;
    var value_62 = false;
    directorStatus.updateProgressThrottled("projectBackup", value_60, value_61);
    var value_63 = director.Items.projectItems.find({
      control: "control4_agent_backup"
    })[0];
    if (!value_63) return Promise.reject(new Error("No backup agent present"));
    var value_64 = _.omit(arg1_84, ["command", "dropbox_token", "path", "upload_path", "download_path", "stream"]);
    var value_65 = {};
    _.each(value_64, function (arg1_85, arg2_41) {
      value_65[arg2_41.toUpperCase()] = arg1_85;
    });
    if (!value_65.INCLUDE_MEDIA) value_65.INCLUDE_COVER_ART = false;
    if (value_65.INCLUDE_MEDIA && typeof value_65.INCLUDE_COVER_ART == "undefined") {
      value_65.INCLUDE_COVER_ART = true;
    }
    return Promise.resolve().then(function () {
      return new Promise(function (resolve_4, reject_4) {
        if (arg1_84.path && !arg1_84.dropbox_token) {
          logger.info("Saving backup to local path: " + arg1_84.path);
          let value_66 = Path.parse(arg1_84.path);
          value_57 = value_66.dir;
          value_58 = value_66.base;
          resolve_4();
        } else {
          fs.ensureDirAsync(projectBackupTempDir).then(function () {
            value_56 = director.temp.path({
              dir: projectBackupTempDir
            });
            return fs.ensureDirAsync(value_56);
          }).then(function () {
            value_57 = value_56;
            value_58 = "project.c4p";
            resolve_4();
          }).catch(function (error_3) {
            reject_4(error_3);
          });
        }
      });
    }).then(function () {
      value_65.DIRECTORY = value_57;
      value_65.FILE_NAME = value_58;
      let backupAgentTimeout_2 = arg1_84.backupAgentTimeout;
      delete arg1_84.backupAgentTimeout;
      return new Promise(function (resolve_5, reject_5) {
        var value_67 = director.onDataToUIWithTimeout(value_63.id, function (arg1_86) {
          if (arg1_86.data && arg1_86.data.backup_finished) {
            value_67({
              clear: true,
              removeListener: true
            });
            resolve_5(arg1_86.data.backup_finished.backup_file_name);
          }
        }, function (arg1_87) {
          reject_5(new Error("Timeout creating backup."));
        }, backupAgentTimeout_2);
        dsdc(value_63.id, "CREATE_AND_SAVE_BACKUP", value_65);
      });
    }).then(function (arg1_88) {
      if (arg1_84.cancelRequest) {
        return Promise.reject(new Error("Cancelled."));
      }
      var value_68 = fs.statSync(arg1_88);
      var size_4 = value_68.size;
      logger.info("Backup agent wrote ", size_4, "bytes");
      if (arg1_84.stream) {
        return new Promise(function (resolve_6, reject_6) {
          value_59 = arg1_84.stream;
          logger.info("Wrote Backup; streaming to client");
          var value_69 = fs.createReadStream(arg1_88);
          value_69.pipe(value_59);
          value_59.once("close", function () {
            logger.info("Backup streaming has finished");
            resolve_6();
          });
          value_59.once("error", reject_6);
          value_69.once("error", reject_6);
        }).finally(function () {
          if (arg1_88 && fs.existsSync(arg1_88)) {
            fs.unlinkSync(arg1_88);
          }
        });
      } else {
        return new Promise(function (resolve_7, reject_7) {
          logger.info("Done backing up.");
          var value_70 = value_61 - value_60;
          value_60 = 50;
          var value_60_2 = value_60;
          if (arg1_84.dropbox_token) {
            directorStatus.updateProgressThrottled("projectBackup", value_60, value_61);
            helper_8(arg1_84.dropbox_token, arg1_88, arg1_84.path, function (arg1_89) {
              value_60 = value_60_2 + arg1_89 / 100 * value_70;
              directorStatus.updateProgressThrottled("projectBackup", value_60, value_61);
            }).timeout(600000).then(function () {
              directorStatus.updateProgressThrottled("projectBackup", 1, 1);
              resolve_7();
            }).catch(function (error_4) {
              reject_7(error_4);
            }).finally(function () {
              if (arg1_88 && fs.existsSync(arg1_88)) {
                fs.unlinkSync(arg1_88);
                if (value_56) fs.removeSync(value_56);
              }
            });
          } else if (arg1_84.upload_path) {
            helper_9(arg1_84.upload_path, arg1_88, function (arg1_90) {
              value_60 = value_60_2 + arg1_90 / 100 * value_70;
              directorStatus.updateProgressThrottled("projectBackup", value_60, value_61);
            }).timeout(300000).then(function () {
              directorStatus.updateProgressThrottled("projectBackup", 1, 1);
              resolve_7();
            }).catch(function (error_5) {
              reject_7(error_5);
            });
          } else {
            value_62 = true;
            directorStatus.updateProgressThrottled("projectBackup", value_61, value_61);
            resolve_7();
          }
        }).finally(function () {
          if (!value_62 && arg1_88 && fs.existsSync(arg1_88)) {
            fs.unlinkSync(arg1_88);
          }
        });
      }
    }).catch(function (error_6) {
      logger.error("Error Backing up: ", error_6.message);
      if (error_6.message != "Cancelled.") {
        throw new Error("Error backing up project to " + arg1_84.path + ", error was " + error_6);
      }
      var value_71 = Path.join(value_57, value_58);
      if (value_71 && fs.existsSync(value_71)) {
        fs.unlinkSync(value_71);
        if (value_56) fs.removeSync(value_56);
      }
    }).finally(function () {
      if (value_56) fs.removeSync(value_56);
    });
  }
  function helper_11(arg1_91) {
    if (typeof arg1_91 == undefined || arg1_91 == "") return;
    return rh.stringToBoolean(arg1_91);
  }
  function helper_12(arg1_92, arg2_42) {
    var value_72 = "";
    var path_3 = arg1_92.path;
    if (arg1_92.dropbox_token || arg1_92.download_path) path_3 = Path.join(value_3, "project.c4p");
    var value_73 = Promise.promisify(director.sendCommand);
    var value_74 = null;
    if (arg1_92.stream) {
      var stream_2 = arg1_92.stream;
      delete arg1_92.stream;
      var value_75 = fs.createWriteStream(path_3);
      stream_2.pipe(value_75);
      value_74 = new Promise(function (resolve_8, reject_8) {
        stream_2.on("error", reject_8);
        value_75.on("close", resolve_8);
        value_75.on("error", reject_8);
      });
    } else if (arg1_92.dropbox_token) {
      var stream_2 = request.post({
        url: "https://content.dropboxapi.com/2/files/download",
        headers: {
          Authorization: "Bearer " + arg1_92.dropbox_token,
          "Dropbox-API-Arg": JSON.stringify({
            path: arg1_92.path
          })
        }
      });
      var value_75 = fs.createWriteStream(path_3);
      stream_2.pipe(value_75);
      value_74 = new Promise(function (resolve_9, reject_9) {
        stream_2.on("error", reject_9);
        value_75.on("close", resolve_9);
        value_75.on("error", reject_9);
      });
    } else if (arg1_92.download_path) {
      var stream_2 = request({
        url: arg1_92.download_path
      });
      var value_75 = fs.createWriteStream(path_3);
      stream_2.pipe(value_75);
      value_74 = new Promise(function (resolve_10, reject_10) {
        stream_2.on("error", reject_10);
        value_75.on("close", resolve_10);
        value_75.on("error", reject_10);
      });
    } else {
      value_74 = Promise.resolve();
    }
    value_74.then(function () {
      var value_76 = director.Items.projectItems.find({
        control: "control4_agent_backup"
      })[0];
      if (!value_76) return Promise.reject(new Error("No backup agent present"));
      var value_77 = Promise.delay(10000);
      var value_78 = _.omit(arg1_92, ["command", "dropbox_token", "path", "upload_path", "download_path"]);
      var value_79 = {};
      if (path_3 == Path.join(value_3, "project.c4p")) {
        value_79.DELETE_FILE_WHEN_DONE = true;
      }
      _.each(value_78, function (arg1_93, arg2_43) {
        value_79[arg2_43.toUpperCase()] = arg1_93;
      });
      if (arg1_92.path) {
        value_79.FILE_NAME = arg1_92.path;
      }
      if (!value_79.INCLUDE_MEDIA) value_79.INCLUDE_COVER_ART = false;
      if (value_79.INCLUDE_MEDIA && typeof value_79.INCLUDE_COVER_ART == "undefined") {
        value_79.INCLUDE_COVER_ART = true;
      }
      value_79.FILE_NAME = path_3;
      return director.sendDeviceCommandPromise(value_76.id, "RESTORE_BACKUP", value_79).then(function (arg1_94) {
        return value_77.then(function () {
          return arg1_94;
        });
      });
    }).then(function (arg1_95) {
      logger.info("Project restore complete.");
      arg2_42(true);
    }).catch(function (error_7) {
      arg2_42(false, "Error loading project " + arg1_92.path + ", error was " + error_7);
    }).finally(function () {});
  }
  function helper_13(idArg, arg2_44, arg3_5) {
    var value_80 = null;
    var value_81 = Promise.promisify(director.sendDeviceCommand);
    return value_81(idArg, "GET_MOUNT_INFO_EX", {}).then(function (arg1_96) {
      value_80 = rh.parser.toJson(arg1_96, {
        sanitize: false,
        object: true
      }).c4soap.mount_info;
      if (!value_80) value_80 = {};
      value_80.id = idArg;
      var value_82 = director.ItemTableIndexedByDevice[idArg];
      if (value_82 != null) {
        value_80.name = value_82.name;
      }
      logger.info("online/offline:", value_80.online);
      if (typeof value_80.online == "undefined") {
        value_80.online = false;
      } else {
        value_80.online = rh.stringToBoolean(value_80.online);
      }
      if (value_80.online) {
        var value_83;
        if (value_80.mount.indexOf("/internal") == 0 || value_80.mount.indexOf("/media") == 0) {
          value_83 = Path.join("/mnt", value_80.mount, arg2_44);
        } else {
          if (fs.existsSync("/mnt/media")) {
            value_83 = Path.join("/mnt/media", value_80.mount, arg2_44);
          } else {
            value_83 = Path.join("/media", value_80.mount, arg2_44);
          }
        }
        logger.info("Looking at usb path " + value_83);
        if (process.platform == "darwin") {
          value_83 = Path.join("/Volumes/media", value_80.mount, arg2_44);
          if (!fs.existsSync(value_83)) {
            value_83 = Path.join("/Volumes/media-1", value_80.mount, arg2_44);
          }
          if (!fs.existsSync(value_83)) {
            logger.error("Unable to access remote usb share from controller.  Please mount controller's media share.");
          }
        }
        value_80.localPath = value_83.substr(0, value_83.length - arg2_44.length);
        value_80.filesPath = value_83;
        return fs.readdirAsync(value_83);
      } else {
        return [];
      }
    }).map(function (arg1_97) {
      var value_84 = fs.statSync(Path.join(value_80.filesPath, arg1_97));
      if (value_84 && arg1_97[0] != "." && (value_84.isDirectory() || arg3_5(arg1_97))) {
        return {
          name: arg1_97,
          size: value_84.size,
          modified: value_84.mtime.toJSON(),
          is_dir: value_84.isDirectory()
        };
      }
    }).filter(function (arg1_98) {
      return arg1_98 != null;
    }).then(function (filesArg) {
      value_80.files = filesArg;
      return value_80;
    });
  }
  function helper_14(arg1_99, arg2_45) {
    var value_85 = director.Items.projectItems.find({
      proxy: "control4_usb_mediastorage"
    });
    if (value_85.length == 0) {
      arg2_45(null, []);
      return;
    }
    var items_12 = [];
    async.eachSeries(value_85, function (arg1_100, arg2_46) {
      helper_13(arg1_100.id, "", arg1_99).then(function (arg1_101) {
        items_12.push(arg1_101);
      }).then(arg2_46).catch(function (error_8) {
        var value_86 = "Error accessing media device id: " + arg1_100.id + ". Error was: " + JSON.stringify(error_8);
        logger.info(value_86);
        arg2_46(value_86);
      });
    }, function (arg1_102, arg2_47) {
      if (arg1_102) {
        arg2_45(arg1_102);
      } else {
        arg2_45(null, items_12);
      }
    });
  }
  function helper_15(arg1_103) {
    return arg1_103.substr(-4) === ".c4p";
  }
  router.get("/api/v1/project/usb", rh.requireAuth("/director-readonly"), function (req_13, res_13) {
    var value_87 = null;
    var SUBSCRIPTIONCLIENT_3 = req_13.query.SUBSCRIPTIONCLIENT;
    if (SUBSCRIPTIONCLIENT_3) {
      var value_87 = ev.addSubscription({
        route: req_13.path,
        url: req_13.originalUrl
      });
      var subscriptionId_3 = value_87.initSubscription(req_13);
      value_87.addEvent({
        OnSystemEvent: "OnMediaDeviceAdded"
      });
      value_87.addEvent({
        OnSystemEvent: "OnMediaDeviceRemoved"
      });
      value_87.on("OnSystemEvent", function (arg1_104) {
        if (arg1_104.evtName == "OnMediaDeviceRemoved") helper_14(helper_15, function (arg1_105, arg2_48) {
          value_87.emitToClient(sift({
            $not: {
              id: arg1_104.iddevice
            }
          }, arg2_48));
        }); else setTimeout(function () {
          helper_14(helper_15, function (arg1_106, arg2_49) {
            value_87.emitToClient(arg2_49);
          });
        }, 2000);
      });
      value_87.on("end", function () {});
      value_87.on("start", function () {
        helper_14(helper_15, function (arg1_107, arg2_50) {
          value_87.emitToClient(arg2_50);
        });
      });
      value_87.init(SUBSCRIPTIONCLIENT_3);
      res_13.send({
        subscriptionId: subscriptionId_3
      });
    } else {
      helper_14(helper_15, function (arg1_108, arg2_51) {
        if (arg1_108) {
          res_13.status(400).send({
            error: arg1_108
          });
          return;
        }
        res_13.send(arg2_51);
      });
    }
  });
  router.get("/api/v1/project/usb/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/api/v1/project/usb/:id([0-9]+)", rh.requireAuth("/director-readonly"), function (req_14, res_14) {
    var value_88 = "";
    if (req_14.query.PATH) value_88 = req_14.query.PATH;
    var value_89 = director.ItemTableIndexedByDevice[Number(req_14.params.id)];
    if (!value_89 || value_89.proxy != "control4_usb_mediastorage") {
      res_14.status(404).send({
        error: "Device ID not found or not a USB device"
      });
      return;
    }
    helper_13(req_14.params.id, value_88, helper_15).then(function (arg1_109) {
      res_14.send(arg1_109);
    }).catch(function (error_9) {
      res_14.status(400).send({
        error: error_9
      });
    });
  });
  router.get("/api/v1/wallpaper", rh.requireAuth("/director-readonly"), function (req_15, res_15) {
    if (fs.existsSync(config.get("wallpaperPath"))) {
      return fs.readdirAsync(config.get("wallpaperPath")).then(function (arg1_110) {
        res_15.send(arg1_110);
      }).catch(function (error_10) {
        res_15.status(error_10.status).send({
          error: "Problem listing wallapper ",
          detail: error_10.toString()
        });
      });
    } else {
      res_15.send([]);
    }
  });
  router.put("/api/v1/wallpaper/:filename", rh.requireAuth("/director-readonly"), function (req_16, res_16) {
    var value_90 = Path.normalize(req_16.params.filename).replace(/^(\.\.[\/\\])+/, "");
    var value_91 = Path.join(value_4, value_90);
    var value_92 = Path.join(config.get("wallpaperPath"), value_90);
    if (value_92) {
      logger.info("Writing wallpaper to " + value_91 + ", dest is " + value_92);
      req_16.on("end", function () {
        fs.copyAsync(value_91, value_92, {
          clobber: true
        }).then(function () {
          return fs.removeAsync(value_91);
        }).then(function () {
          res_16.send({});
        }).catch(function (error_11) {
          logger.error(error_11);
          res_16.status(500).send({
            error: "Filesystem error with " + req_16.params.filename,
            detail: error_11.toString()
          });
        });
      });
      req_16.on("error", function (arg1_111) {
        res_16.status(500).send({
          error: "Failed to write " + req_16.params.filename,
          detail: arg1_111.toString()
        });
      });
      try {
        req_16.pipe(fs.createWriteStream(value_91));
      } catch (error_12) {
        res_16.status(500).send({
          error: "Unable to write " + req_16.params.filename,
          detail: error_12.toString()
        });
      }
    } else {
      res_16.status(400).send({
        error: "unable to write to " + value_92
      });
    }
  });
  var value_4 = Path.join(config.get("brokerTempPath"), "wallpaperupload");
  fs.removeSync(value_4);
  fs.ensureDirSync(value_4);
  router.delete("/api/v1/wallpaper/:filename", rh.requireAuth("/director-readonly"), function (req_17, res_17) {
    var value_93 = Path.normalize(req_17.params.filename).replace(/^(\.\.[\/\\])+/, "");
    var value_94 = Path.join(config.get("wallpaperPath"), value_93);
    if (value_94) {
      logger.info("Deleting wallpaper " + value_94);
      fs.unlinkAsync(value_94).then(function () {
        res_17.end();
      }).catch(function (error_13) {
        res_17.status(400).send({
          error: "Problem deleting " + req_17.params.filename,
          detail: error_13.toString()
        });
      });
    } else {
      res_17.status(400).send({
        error: req_17.params.filename + " is not a .c4i or .c4z file"
      });
    }
  });
}
