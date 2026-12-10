// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var fs = require("fs-extra");
var rh = require("./routeHelper");
var child_process = require("child_process");
var os = require("os");
var _ = require("lodash");
var Path = require("path");
var config = module.exports = require("nconf").use("memory").argv().env().file({
  file: "./brokerconfig.json"
});
function loadConfig() {
  try {
    if (process.platform == "win32" || process.platform == "darwin" || config.get("inContainer")) {
      var value_2 = fs.readFileSync(config.get("urlVault"), "utf8");
      if (value_2) {
        var value_3 = rh.parseXML(value_2);
        var url_2 = value_3.urls.url;
        _.each(url_2, function (arg1) {
          if (typeof config.get(arg1.name) == "undefined") {
            config.set(arg1.name, arg1.value);
          } else {
            console.log("Config: " + arg1.name + " in brokerconfig.json is overriding url_vault.xml");
          }
        });
      }
    } else {
      console.log("Updating broker config from controller registry.");
      var value_4 = child_process.execSync("registry list").toString();
      var value_5 = value_4.split(/[\n|\r]/m);
      for (var value_6 = 2; value_6 < value_5.length; value_6++) {
        var value_7 = value_5[value_6].split(/\t/);
        if (Array.isArray(value_7) && value_7.length == 3) {
          var value_8 = value_7[0].trim();
          var value_9 = value_7[1].trim();
          console.log("Updating:", value_8, ", to Value:", value_9, "from the controller registry.");
          if (typeof config.get(value_8) == "undefined") {
            config.set(value_8, value_9);
          } else {
            console.log("Config: " + value_8 + " in brokerconfig.json is overriding registry");
          }
        }
      }
    }
  } catch (error) {
    console.log("Config: error reading urlVault at " + config.get("urlVault"));
  }
  var value_10 = config.get("categoriesMap");
  try {
    if (!value_10) value_10 = "CategoriesMap.xml";
    var value_2 = fs.readFileSync(value_10, "utf8");
    if (value_2) {
      var value_11 = rh.parseXML(value_2);
      if (value_11.categories && value_11.categories.category) value_11 = value_11.categories.category;
      config.categories = {};
      config.categories.MapByProxy = {};
      config.categories.MapByWildcard = {};
      config.categories.MapByCategory = {};
      config.categories.MapByControl = {};
      for (var value_6 = 0; value_6 < value_11.length; value_6++) {
        var value_12 = value_11[value_6];
        value_12.name = value_12.name.replace(/ /g, "_");
        value_12.name = value_12.name.replace(/\//g, "_");
        value_12.name = value_12.name.toLowerCase().trim();
        var items = [];
        var items_2 = [];
        if (value_12.control) {
          var value_13 = value_12.control.trim();
          var value_14 = value_13.replace("*", "");
          if (!config.categories.MapByControl[value_14]) config.categories.MapByControl[value_14] = [];
          config.categories.MapByControl[value_14].push(value_12.name.trim());
        }
        if (value_12.proxy) {
          if (!Array.isArray(value_12.proxy)) value_12.proxy = [value_12.proxy];
          for (var value_15 = 0; value_15 < value_12.proxy.length; value_15++) {
            var value_16 = value_12.proxy[value_15].trim();
            var value_17 = value_16.replace("*", "");
            items.push(value_17.trim());
            if (value_16.indexOf("*") == -1) {
              if (!config.categories.MapByProxy[value_16]) config.categories.MapByProxy[value_16] = [];
              config.categories.MapByProxy[value_16].push(value_12.name.trim());
            } else {
              value_16 = value_16.replace("*", "").trim();
              if (!config.categories.MapByWildcard[value_16]) config.categories.MapByWildcard[value_16] = [];
              config.categories.MapByWildcard[value_16].push(value_12.name.trim());
            }
          }
        }
        if (items.length > 0 || items_2.length > 0) {
          config.categories.MapByCategory[value_12.name] = {
            proxy: items,
            control: items_2
          };
        }
      }
    }
  } catch (error_2) {
    console.log("Config: error reading categoriesMap at " + value_10);
  }
  if (!config.get("sddpConfLocation")) {
    if (process.platform == "win32" || process.platform == "darwin") {
      config.set("sddpConfLocation", "sddpd.conf");
    } else {
      config.set("sddpConfLocation", "/opt/control4/etc/sddpd.conf");
    }
  }
  if (config.get("systemCommonName")) {
    var value_18 = config.get("systemCommonName").match(/(.*)_([0-9A-F]{12})/);
    if (value_18) {
      if (!config.get("primaryControllerDriver")) {
        config.set("primaryControllerDriver", value_18[1] + ".c4i");
      }
      if (!config.get("systemMacAddress")) {
        config.set("systemMacAddress", value_18[2]);
      }
    }
  }
  if (!config.get("sysmanIP")) config.set("sysmanIP", "127.0.0.1");
  if (!config.get("primaryControllerDriver")) {
    try {
      var value_2 = fs.readFileSync(config.get("sddpConfLocation"), "utf8");
      if (value_2) {
        var value_18 = value_2.match(/Driver\s*=\s*(\S*)/);
        if (value_18 && value_18.length > 1) {
          config.set("primaryControllerDriver", value_18[1]);
        }
      }
    } catch (error_3) {
      console.log("Config: error reading " + config.get("sddpConfLocation"));
    }
  }
  var value_19;
  var value_20;
  if (process.platform == "win32" || process.platform == "darwin" || config.get("inContainer")) {
    var value_21 = os.networkInterfaces();
    _.forOwn(value_21, function (arg1_2) {
      var value_23 = _.find(arg1_2, function (arg1_3) {
        return arg1_3.family == "IPv4" && !arg1_3.internal && arg1_3.mac != "00:00:00:00:00:00";
      });
      if (value_23) {
        value_19 = value_23.mac.replace(/[:\-]/g, "").toUpperCase();
        config.set("localIP", value_23.address);
        return false;
      }
    });
  } else {
    let value_24 = "sysman net iface";
    if (process.platform == "darwin") value_24 = "ssh root@" + config.get("ip") + " \"" + value_24 + "\"";
    let value_25 = child_process.execSync(value_24).toString();
    if (value_25) value_25 = value_25.match(/([\s\S]+?)OK/m)[1];
    if (value_25) {
      let value_26 = parseStatus(value_25);
      for (let value_27 in value_26) {
        let value_28 = "sysman net iface " + value_27 + " real";
        if (process.platform == "darwin") value_28 = "ssh root@" + config.get("ip") + " \"" + value_28 + "\"";
        let value_29 = child_process.execSync(value_28).toString();
        if (value_29) value_29 = value_29.match(/([\s\S]+?)OK/m)[1];
        if (value_29) {
          let value_30 = parseStatus(value_29);
          if (value_30.address && value_30.up == "1") value_20 = value_30.address;
          if (value_27 == "eth0") value_19 = value_30.mac.replace(/[:\-]/g, "").toUpperCase();
        }
      }
    }
    config.set("localIP", value_20);
    console.log("Determined macaddress of eth0: " + value_19 + " and localIP " + value_20);
  }
  if (value_19) {
    config.set("systemMacAddress", value_19);
  } else {
    console.log("Config error: Unable to determine MAC address");
  }
  if ((process.platform == "win32" || process.platform == "darwin" || config.get("inContainer")) && !config.get("systemCommonName")) {
    config.set("systemCommonName", "control4_virtual_FFFFFFFFFFFF");
  } else if (!config.get("systemCommonName")) {
    let value_31 = "sysman commonname";
    if (process.platform == "darwin") value_31 = "ssh root@" + config.get("ip") + " \"" + value_31 + "\"";
    let value_32 = child_process.execSync(value_31).toString();
    if (value_32) value_32 = value_32.match(/([\s\S]+?)\sOK/m)[1];
    config.set("systemCommonName", value_32);
  }
  if (!config.get("unzipExecutable")) {
    if (process.platform == "win32" && fs.existsSync("..\\Director\\unzip.exe")) {
      config.set("unzipExecutable", "..\\Director\\unzip.exe");
    } else {
      config.set("unzipExecutable", "unzip");
    }
  }
  if (!config.get("wallpaperPath")) {
    config.set("wallpaperPath", "/media/wallpaper/user");
  }
  if (!config.get("brokerTempPath")) {
    if (process.platform == "win32" || process.platform == "darwin") {
      config.set("brokerTempPath", Path.join(os.tmpdir(), "brokertemp"));
    } else {
      config.set("brokerTempPath", "/mnt/internal/brokertemp");
    }
  }
  fs.ensureDirSync(config.get("brokerTempPath"));
  if (!config.get("mediaPath")) {
    if (process.platform == "win32" || config.get("inContainer")) {
      if (config.get("appdataBrokerPath")) {
        config.set("mediaPath", Path.join(config.get("appdataBrokerPath"), "media"));
      } else {
        config.set("mediaPath", "media");
      }
    } else if (process.platform == "darwin") {
      config.set("mediaPath", "/Volumes/media");
    } else {
      config.set("mediaPath", "/media");
    }
  }
  if (!config.get("mediaDbPath")) {
    if (process.platform == "win32") {
      if (config.get("appdataBrokerPath")) {
        config.set("mediaDbPath", Path.join(config.get("appdataBrokerPath"), "media", "mm.db"));
      } else {
        config.set("mediaDbPath", "media", "mm.db");
      }
    } else if (process.platform == "darwin") {
      config.set("mediaDbPath", "/Volumes/media/images/db/mm.db");
    } else {
      config.set("mediaDbPath", "/control4/db/mm.db");
    }
  }
  if (!config.get("c4iLocation")) {
    if (process.platform == "win32") {
      if (config.get("appdataBrokerPath")) {
        config.set("c4iLocation", Path.join(config.get("appdataBrokerPath"), "etc", "c4i"));
      } else {
        config.set("c4iLocation", "c4i");
      }
    } else if (process.platform == "darwin") {
      config.set("c4iLocation", "/Volumes/media/images/c4i");
    } else {
      config.set("c4iLocation", "/opt/control4/var/drivers/c4i");
    }
  }
  if (!config.get("c4zLocation")) {
    if (process.platform == "win32") {
      if (config.get("appdataBrokerPath")) {
        config.set("c4zLocation", Path.join(config.get("appdataBrokerPath"), "etc", "c4z"));
      } else {
        config.set("c4zLocation", "c4z");
      }
    } else if (process.platform == "darwin") {
      config.set("c4zLocation", "/Volumes/media/images/c4z");
    } else {
      config.set("c4zLocation", "/mnt/internal/c4z");
    }
  }
  if (!config.get("api.cert_file")) {
    if (process.platform == "win32" || process.platform == "darwin" || config.get("inContainer")) {
      config.set("api.cert_file", "api.pem");
    } else {
      config.set("api.cert_file", "/etc/openvpn/api.pem");
    }
  }
  if (!config.get("client_cert_file")) {
    if (process.platform == "win32" || config.get("inContainer")) {
      config.set("client_cert_file", "client.pem");
    } else {
      config.set("client_cert_file", "/etc/openvpn/client.pem");
    }
  }
  if (!config.get("cacert")) {
    if (process.platform == "win32" || config.get("inContainer")) {
      config.set("cacert", "cacert.pem");
    } else {
      config.set("cacert", "/etc/openvpn/cacert.pem");
    }
  }
  if (!config.get("locator.service_url")) {
    config.set("locator.service_url", "https://apis.control4.com/locator/v1/soap");
  }
  if (!config.get("systemVersion")) {
    if (process.platform == "win32" || process.platform == "darwin" || config.get("inContainer")) {
      config.set("systemVersion", "unsupported on this platform");
    } else {
      var value_22 = child_process.execSync("dpkg -s system-version");
      let value_33 = value_22.toString().match(/Version: (.*)/);
      if (value_33.length < 2) {
        throw new Error("Unable to determine system-version");
      } else {
        config.set("systemVersion", value_33[1]);
      }
    }
  }
  if (!config.get("directorContactTimeout")) config.set("directorContactTimeout", 60);
  if (!config.get("projectParseWatchdog")) config.set("projectParseWatchdog", 600);
  if (!config.get("serverIp")) config.set("serverIp", "localhost");
  if (!config.get("serverPort")) config.set("serverPort", 3000);
  if (process.platform == "win32" && !config.get("ip")) {
    config.set("ip", "127.0.0.1");
  }
  if (!config.get("ip")) {
    config.set("ip", "/var/run/director.socket");
  }
  if (!config.get("port")) config.set("port", 5020);
  if (!config.get("supportScriptsPath")) {
    config.set("supportScriptsPath", "/mnt/internal/support/support-scripts.json");
  }
  if (!config.get("supportScriptFieldsToDisplay")) {
    const items_3 = ["id", "name", "description", "detailedDescription"];
    config.set("supportScriptFieldsToDisplay", items_3);
  }
  if (!config.get("supportScriptAllowablePrefixes")) {
    const items_4 = ["luajit", "sh"];
    config.set("supportScriptAllowablePrefixes", items_4);
  }
}
function parseStatus(arg1_4) {
  var value_34 = {};
  var value_35 = arg1_4.split(/\n/);
  _.each(value_35, function (arg1_5) {
    var value_36 = arg1_5.split(/=/);
    if (value_36[0]) value_34[value_36[0]] = value_36[1];
  });
  return value_34;
}
loadConfig();
