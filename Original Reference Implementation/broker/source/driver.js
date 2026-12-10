// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var _ = require("lodash");
var util = require("util");
var router = require("express").Router();
var sift = require("sift");
var events = require("events");
var async = require("async");
var url = require("url");
var Path = require("path");
var stream = require("stream");
var Promise = require("bluebird");
var fs = Promise.promisifyAll(require("fs-extra"));
var request = Promise.promisifyAll(require("request"));
var config = require("./config");
var rh = require("./routeHelper.js");
var NodeCache = require("node-cache");
var DriverSearchCache = new NodeCache({
  stdTTL: 30,
  checkperiod: 10
});
var ManufacturerSearchCache = new NodeCache({
  stdTTL: 30,
  checkperiod: 10
});
var logger = null;
var driverServiceUrl = "";
var driverWatcher = null;
var director = null;
var driverTempPath = Path.join(config.get("brokerTempPath"), "drivers");
exports.init = function () {
  logger = require("./logger");
  director = require("./director");
  driverWatcher = require("./driverWatcher");
  driverServiceUrl = config.get("solr.drivers_url");
  if (driverServiceUrl) driverServiceUrl = url.parse(driverServiceUrl).href;
  DriverSearchCache.on("expired", function (arg1) {
    logger.info("expired ", arg1, " from driver search cache");
  });
  fs.removeSync(driverTempPath);
  router.use(driverWatcher.scanDriversMiddleWare);
  setupRoutes();
  return router;
};
function setupRoutes() {
  function helper(arg1_2) {
    var value_2 = driverServiceUrl + "drivers/select";
    logger.info("Requesting ", value_2);
    var arg1_2_2 = arg1_2;
    if (Array.isArray(arg1_2)) {
      arg1_2_2 = "(" + arg1_2.join(" OR ") + ")";
    }
    return request.postAsync({
      url: value_2,
      form: {
        q: "filename:" + arg1_2_2,
        fl: "version,filename",
        start: 0,
        rows: 1000,
        wt: "json"
      },
      json: true,
      timeout: 5000
    }).then(function (arg1_3) {
      if (arg1_3.statusCode == 200) {
        var numFound_2 = arg1_3.body.response.numFound;
        if (numFound_2 == 1) {
          return arg1_3.body.response.docs[0];
        } else return arg1_3.body.response.docs;
      } else {
        return Promise.reject(new Error("Error retrieving driver version: " + arg1_3.statusCode));
      }
    });
  }
  function helper_2() {
    var value_3 = driverServiceUrl + "drivers/select?q=replace:[%27%27%20TO%20*]&fl=replace,filename&wt=json";
    logger.info("Requesting ", value_3);
    return request.getAsync({
      url: value_3,
      json: true,
      timeout: 5000
    }).then(function (arg1_4) {
      if (arg1_4.statusCode == 200) {
        return arg1_4.body.response.docs;
      } else {
        return Promise.reject(new Error("Error retrieving online replaces data: " + arg1_4.statusCode));
      }
    });
  }
  function helper_3(arg1_5, arg2) {
    if (arg1_5 == "") {
      arg2({});
      return;
    }
    var value_4 = encodeURI(driverServiceUrl + "solr/drivers/browse?filename:*.c4i&start=0&rows=0&facet=true&facet.field=manufacturer&wt=json&q=" + arg1_5);
    logger.info("Requesting ", value_4);
    request({
      url: value_4,
      json: true
    }, function (arg1_6, arg2_2, arg3) {
      if (!arg1_6 && arg2_2.statusCode == 200) {
        var manufacturer_2 = arg3.facet_counts.facet_fields.manufacturer;
        var value_5 = {};
        for (var value_6 = 0; value_6 < manufacturer_2.length; value_6 += 2) {
          value_5[manufacturer_2[value_6]] = manufacturer_2[value_6 + 1];
        }
        arg2(value_5);
      }
    });
  }
  router.get("/onlineversion/:fileName", rh.requireAuth("/director-readonly"), function (req, res) {
    helper(req.params.fileName).then(function (arg1_7) {
      res.send(arg1_7);
    }).catch(function (error_2) {
      res.status(400).send({
        error: error_2.message
      });
    });
  });
  router.get("/onlineversion", rh.requireAuth("/director-readonly"), function (req_2, res_2) {
    var value_7 = _.uniq(_.map(director.Items.projectItems.find({
      type: {
        $in: [6, 7]
      }
    }), "filename"));
    helper(value_7).then(function (arg1_8) {
      res_2.send(arg1_8);
    }).catch(function (error_3) {
      res_2.status(400).send({
        error: error_3.message
      });
    });
  });
  router.get("/onlinereplaces", rh.requireAuth("/director-readonly"), function (req_3, res_3) {
    helper_2().then(function (arg1_9) {
      res_3.send(arg1_9);
    }).catch(function (error_4) {
      res_3.status(400).send({
        error: error_4.message
      });
    });
  });
  router.get("/manufacturers", rh.requireAuth("/director-readonly"), function (req_4, res_4) {
    var value_8 = helper_7(req_4.query);
    var local_2 = value_8.local;
    value_8.local = undefined;
    delete value_8.local;
    var value_9 = "";
    if (local_2 != true) value_9 = helper_6("*:*", value_8);
    ManufacturerSearchCache.get(req_4.originalUrl, function (arg1_10, arg2_3) {
      if (!arg2_3) {
        helper_3(value_9, function (arg1_11) {
          var value_10 = {
            isProxy: false,
            isAgent: false
          };
          if (value_8.proxy) value_10.primaryProxy = value_8.proxy;
          if (value_8.combo) value_10.isCombo = true;
          var localDrivers_2 = driverWatcher.getLocalDrivers(value_10, value_8);
          var value_11 = {};
          if (local_2 != false) _.each(localDrivers_2, function (arg1_12, arg2_4) {
            if (!value_11[arg1_12.manufacturer]) value_11[arg1_12.manufacturer] = 1; else value_11[arg1_12.manufacturer]++;
          });
          var value_12 = _.merge(_.clone(arg1_11), value_11, function (arg1_13, arg2_5) {
            if (!arg1_13) return arg2_5;
            if (!arg2_5) return arg1_13;
            return arg1_13 + arg2_5;
          });
          if (value_12.length > 0) ManufacturerSearchCache.set(req_4.originalUrl, value_12, function (arg1_14, arg2_6) {
            logger.info("added ", req_4.originalUrl, " to manufacturer search cache.");
          });
          logger.info("Found ", Object.keys(value_12).length, " manufacturers with this query.");
          res_4.send(value_12);
        });
      } else {
        logger.info("Sending cached value");
        res_4.send(arg2_3);
      }
    });
  });
  var value = 100;
  function helper_4(arg1_15, arg2_7, arg3_2, arg4, arg5, arg6) {
    if (arg1_15 == "") {
      arg6([]);
      return;
    }
    var value_13 = encodeURI(driverServiceUrl + "solr/drivers/browse?fl=name,manufacturer,control,controlMethod,searchType,dateLastModified,category:composerCategory,model,certified,proxy:primaryProxy,creator,filename,minimumOSVersion&rows=" + arg3_2 + "&facet=false&header=false&start=" + arg2_7 + "&wt=json&json.nl=arrarr&q=" + arg1_15);
    if (arg4 && arg4 != "" && ["matchScore", "local"].indexOf(arg4) == -1) {
      if (!arg5 || arg5 == "") arg5 = "asc";
      arg5 = arg5.toLowerCase();
      if (arg5 != "asc") arg5 = "desc";
      value_13 = value_13 + "&sort=" + arg4 + "%20" + arg5;
    }
    request({
      url: value_13,
      json: true,
      timeout: 8000
    }, function (arg1_16, arg2_8, arg3_3) {
      if (!arg1_16 && arg2_8.statusCode == 200) {
        var response_2 = arg3_3.response;
        arg6(arg3_3.response);
      } else arg6();
    });
  }
  function helper_5(arg1_17) {
    var items = ["+", "-", "&", "!", "(", ")", "{", "}", "[", "]", "^", "\"", "~", "*", "?", ":", "\\"];
    var RegExp_2 = new RegExp("(\\" + items.join("|\\") + ")", "g");
    return arg1_17.replace(RegExp_2, "\\$1");
  }
  function helper_6(arg1_18, arg2_9) {
    var arg1_18_2 = arg1_18;
    var length_2 = Object.keys(arg2_9).length;
    for (var value_14 = 0; value_14 < length_2; value_14++) {
      var value_15 = Object.keys(arg2_9)[value_14];
      var value_16 = arg2_9[value_15];
      if (value_15 == "proxy") value_15 = "primaryProxy";
      if (value_14 == 0) arg1_18_2 += " AND (";
      if (value_14 > 0) arg1_18_2 += " AND ";
      if (value_15 == "certified") {
        arg1_18_2 += "( (certified:true OR manufacturer:Control4 OR manufacturer:Pakedge OR manufacturer:Triad OR creator:Control4) AND NOT control:av_gen )";
      } else if (value_15 == "manufacturer") {
        var value_17 = value_16.split(",");
        if (value_17.length > 1) {
          arg1_18_2 += "( " + value_17.join(" OR ") + " )";
        } else {
          arg1_18_2 += value_15 + ":\"" + value_16 + "\"";
        }
      } else {
        arg1_18_2 += value_15 + ":\"" + value_16 + "\"";
      }
      if (value_14 == length_2 - 1) arg1_18_2 += ")";
    }
    return arg1_18_2;
  }
  router.get("", rh.requireAuth("/director-readonly"), function (req_5, res_5) {
    var KEY_2 = req_5.query.KEY;
    var SORTBY_2 = req_5.query.SORTBY;
    var SORTORDER_2 = req_5.query.SORTORDER;
    if (SORTBY_2 && ["name", "searchType", "proxy", "manufacturer", "creator", "model", "dateLastModified", "control", "controlMethod", "certified", "filename", "minimumOSVersion"].indexOf(SORTBY_2) == -1) {
      res_5.status(400).send({
        error: "Unsupported sort term"
      });
      return;
    }
    var KEY_2_2 = KEY_2;
    var KEY_2_3 = KEY_2;
    if (!KEY_2) {
      KEY_2_3 = "";
      KEY_2_2 = "*:*";
    }
    var value_18 = helper_7(req_5.query);
    var driverList_2 = value_18.driverList;
    var searchType_2 = value_18.searchType;
    var local_3 = value_18.local;
    value_18.local = undefined;
    value_18.driverList = undefined;
    value_18.searchType = undefined;
    delete value_18.local;
    delete value_18.driverList;
    delete value_18.searchType;
    if (!local_3) {
      if (driverList_2) {
        KEY_2_2 = "filename:(";
        for (var value_19 = 0; value_19 < driverList_2.length; value_19++) {
          KEY_2_2 = KEY_2_2 + driverList_2[value_19];
          if (value_19 != driverList_2.length - 1) KEY_2_2 = KEY_2_2 + " OR ";
        }
        KEY_2_2 = KEY_2_2 + ")";
      } else if (searchType_2) {
        KEY_2_2 = "*:* AND searchType:\"" + searchType_2 + "\"";
      } else KEY_2_2 = helper_6(KEY_2_2, value_18);
    } else KEY_2_2 = "";
    var number = Number(req_5.query.RPP);
    if (!number) number = 50;
    var number_2 = Number(req_5.query.PAGE);
    if (!number_2) number_2 = 1;
    DriverSearchCache.get(req_5.originalUrl, function (arg1_19, arg2_10) {
      if (!arg2_10) {
        var items_2 = [];
        var value_20 = null;
        async.parallel([function (arg1_20) {
          helper_4(KEY_2_2, 0, value, SORTBY_2, SORTORDER_2, function (arg1_21) {
            items_2 = arg1_21 || ({});
            arg1_20();
          });
        }, function (arg1_22) {
          if (searchType_2) {
            value_20 = driverWatcher.getLocalDriversBySearchType(searchType_2);
          } else {
            value_20 = driverWatcher.getLocalDrivers({
              isProxy: false,
              isAgent: false
            });
          }
          var value_21 = 0;
          if (KEY_2_3 != "") {
            value_21 = 0.5;
          }
          value_20 = helper_10(KEY_2_3, value_20, ["name", "manufacturer", "control", "controlMethod", "model", "category", "filename"], value_21);
          arg1_22();
        }], function (arg1_23, arg2_11) {
          var items_3 = [];
          var value_22 = 0;
          var value_23 = 0;
          if (items_2 && items_2.numFound) value_23 = items_2.numFound;
          var value_24 = 0;
          if (items_2 && typeof items_2.docs != "undefined" && items_2.numFound > items_2.docs.length) {
            logger.info("More results on solr than max length returned.");
            value_24 = items_2.docs.length;
          }
          if (typeof local_3 == "undefined" || local_3 == true) {
            _.each(value_20, function (arg1_24, arg2_12) {
              if (driverList_2 && driverList_2.indexOf(arg1_24.filename) == -1) {
                return;
              }
              if (["control4_neeo_remote.c4z", "control4_remote_hub.c4z"].indexOf(arg1_24.filename) != -1) return;
              if (arg1_24.manufacturer && arg1_24.control && arg1_24.creator) {
                var value_28 = arg1_24.manufacturer.toLowerCase();
                if (arg1_24.controlMethod != "av_gen" && (value_28 == "control4" || value_28 == "pakedge" || value_28 == "triad" || arg1_24.creator.toLowerCase == "control4")) arg1_24.CertifiedOrMadeByControl4 = true;
              }
              if (arg1_24.certified) arg1_24.CertifiedOrMadeByControl4 = true;
              var value_29 = {
                name: arg1_24.name,
                manufacturer: arg1_24.manufacturer,
                certified: arg1_24.certified,
                dateLastModified: arg1_24.modified,
                creator: arg1_24.creator,
                model: arg1_24.model,
                control: arg1_24.control,
                controlMethod: arg1_24.controlMethod,
                searchType: arg1_24.searchTypes && arg1_24.searchTypes.length ? arg1_24.searchTypes[0] : undefined,
                proxy: arg1_24.primaryProxy,
                combo: arg1_24.isCombo,
                category: arg1_24.category,
                filename: arg1_24.filename,
                minimumOSVersion: arg1_24.minimumOSVersion,
                local: true,
                matchScore: arg1_24.matchScore
              };
              items_3.push(value_29);
            });
          }
          if (items_2 && items_2.docs) items_2.docs = helper_10(KEY_2_3, items_2.docs, ["name", "manufacturer", "control", "controlMethod", "model", "category", "filename"], 0);
          _.each(items_2.docs, function (arg1_25) {
            arg1_25.local = false;
            if (arg1_25.manufacturer && arg1_25.control && arg1_25.creator) {
              var value_30 = arg1_25.manufacturer.toLowerCase();
              if (arg1_25.controlMethod != "av_gen" && (value_30 == "control4" || value_30 == "pakedge" || value_30 == "triad" || arg1_25.creator.toLowerCase == "control4")) arg1_25.CertifiedOrMadeByControl4 = true;
            }
            if (arg1_25.certified) arg1_25.CertifiedOrMadeByControl4 = true;
            if (typeof arg1_25.proxy == "undefined") arg1_25.proxy = "";
            items_3.push(arg1_25);
          });
          if (value_18.certified == true) {
            value_18.CertifiedOrMadeByControl4 = true;
            delete value_18.certified;
          }
          var value_25 = helper_8(value_18, items_3);
          if (typeof SORTBY_2 != "undefined") {
            var value_26 = false;
            if (SORTBY_2.indexOf("date") != -1) value_26 = true;
            let value_31 = value_25.sort((arg1_26, arg2_13) => {
              if (!value_26) {
                arg1_26 = (arg1_26[SORTBY_2] === undefined ? "zzzzzz" : arg1_26[SORTBY_2]).toString().toUpperCase();
                arg2_13 = (arg2_13[SORTBY_2] === undefined ? "zzzzzz" : arg2_13[SORTBY_2]).toString().toUpperCase();
              } else {
                arg1_26 = Date.parse(arg1_26);
                arg2_13 = Date.parse(arg2_13);
              }
              if (arg1_26 > arg2_13) return 1;
              if (arg1_26 < arg2_13) return -1;
              return 0;
            });
            if (SORTORDER_2 == "desc") {
              value_25 = value_31.reverse();
            } else {
              value_25 = value_31;
            }
          }
          value_22 = sift({
            local: true
          }, value_25).length;
          var value_27 = {
            solrTotal: value_23,
            solrCount: value_24,
            localTotal: value_22,
            keyword: KEY_2_3,
            total: value_22 + value_23,
            solrquery: KEY_2_2,
            filterfields: value_18,
            data: value_25
          };
          helper_9(number_2, number, SORTBY_2, SORTORDER_2, value_27, function (arg1_27) {
            res_5.send(arg1_27);
          });
          DriverSearchCache.set(req_5.originalUrl, value_27, function (arg1_28, arg2_14) {
            logger.info("added ", req_5.originalUrl, " to driver search cache.");
          });
        });
      } else {
        logger.info("Sending cached value");
        helper_9(number_2, number, SORTBY_2, SORTORDER_2, arg2_10, function (arg1_29) {
          res_5.send(arg1_29);
        });
      }
    });
  });
  function helper_7(arg1_30) {
    var value_32 = {};
    if (arg1_30.DRIVERLIST) value_32.driverList = arg1_30.DRIVERLIST.split(/,/);
    if (arg1_30.MANUFACTURER) value_32.manufacturer = arg1_30.MANUFACTURER;
    if (arg1_30.CERTIFIED) value_32.certified = rh.stringToBoolean(arg1_30.CERTIFIED);
    if (arg1_30.SOURCE) {
      if (typeof arg1_30.SOURCE != "string") {
        throw new Error("Multiple source terms specified.");
      }
      if (arg1_30.SOURCE.toLowerCase() == "local") value_32.local = true; else if (arg1_30.SOURCE.toLowerCase() == "online") value_32.local = false; else if (arg1_30.SOURCE.toLowerCase() == "both") {} else {
        throw new Error("Unknown source term specified. (local or online or both)");
      }
    }
    if (arg1_30.SEARCHTYPE) value_32.searchType = arg1_30.SEARCHTYPE;
    if (arg1_30.CATEGORY) value_32.category = arg1_30.CATEGORY;
    if (arg1_30.CONTROL) value_32.control = arg1_30.CONTROL;
    if (arg1_30.CONTROLMETHOD) value_32.controlMethod = arg1_30.CONTROLMETHOD;
    if (arg1_30.PROXY) value_32.proxy = arg1_30.PROXY;
    if (arg1_30.COMBO && rh.stringToBoolean(arg1_30.COMBO)) value_32.combo = true;
    return value_32;
  }
  function helper_8(arg1_31, arg2_15) {
    var value_33 = _.clone(arg1_31);
    for (var value_34 in value_33) {
      if (typeof value_33[value_34] == "string") {
        let value_35 = value_33[value_34].split(",");
        if (value_35.length > 1) {
          value_33[value_34] = {
            $in: value_35
          };
        }
      }
    }
    if (Object.keys(value_33).length > 0) {
      return sift(value_33, arg2_15);
    }
    return arg2_15;
  }
  function helper_9(totalPagesArg, arg2_16, arg3_4, arg4_2, arg5_2, arg6_2) {
    var value_36 = arg2_16 * (totalPagesArg - 1);
    var value_37 = arg2_16 * totalPagesArg;
    if (value_37 > arg5_2.data.length && totalPagesArg * arg2_16 > 100) {
      if (arg5_2.solrCount < arg5_2.solrTotal) {
        var value_38 = value_37 - (arg5_2.solrCount + arg5_2.localTotal);
        logger.info("Getting ", value_38, " more records from solr");
        helper_4(arg5_2.solrquery, arg5_2.solrCount, value_38, arg3_4, arg4_2, function (arg1_32) {
          var items_5 = [];
          _.each(arg1_32.docs, function (arg1_33) {
            arg1_33.local = false;
            if (typeof arg1_33.proxy == "undefined") arg1_33.proxy = [""];
            if (typeof arg1_33.proxy == "string") arg1_33.proxy = [arg1_33.proxy];
            arg5_2.data.push(arg1_33);
          });
          arg5_2.solrCount += arg1_32.docs.length;
          arg1_32.docs = helper_10(arg5_2.keyword, arg1_32.docs, ["name", "manufacturer", "control", "model", "category", "filename"], 0);
          if (value_37 > arg5_2.total) value_37 = arg5_2.total;
          var value_41 = Math.ceil(arg5_2.total / arg2_16);
          var items_6 = [];
          var value_42 = {
            page: totalPagesArg,
            totalPages: value_41,
            totalResults: arg5_2.solrTotal + arg5_2.localTotal,
            data: items_6
          };
          if (arg5_2.data.length < value_37) {
            value_37 = arg5_2.data.length;
            value_42.totalPages = totalPagesArg;
            value_42.totalResults = value_37;
          }
          for (var value_36_3 = value_36; value_36_3 < value_37; value_36_3++) items_6.push(arg5_2.data[value_36_3]);
          logger.info("got more data from solr, totalResults = ", value_42.totalResults);
          arg6_2(value_42);
          return;
        });
        return;
      } else {
        value_37 = arg5_2.data.length;
      }
    }
    if (value_37 > arg5_2.total) value_37 = arg5_2.total;
    var value_39 = Math.ceil(arg5_2.total / arg2_16);
    var items_4 = [];
    var value_40 = {
      page: totalPagesArg,
      totalPages: value_39,
      totalResults: arg5_2.solrTotal + arg5_2.localTotal,
      data: items_4
    };
    if (arg5_2.data.length < value_37) {
      value_37 = arg5_2.data.length;
      value_40.totalPages = totalPagesArg;
      value_40.totalResults = value_37;
    }
    for (var value_36_2 = value_36; value_36_2 < value_37; value_36_2++) items_4.push(arg5_2.data[value_36_2]);
    arg6_2(value_40);
  }
  function helper_10(arg1_34, arg2_17, arg3_5, arg4_3) {
    var items_7 = [];
    _.each(arg2_17, function (arg1_35) {
      var value_43 = 0;
      if (arg1_34 == "") {
        value_43 = 1;
      } else {
        value_43 = helper_12(arg1_34, arg1_35, arg3_5);
      }
      if (value_43 >= arg4_3) {
        arg1_35.matchScore = value_43;
        items_7.push(arg1_35);
      }
    });
    return items_7.sort(function (arg1_36, arg2_18) {
      return arg2_18.matchScore - arg1_36.matchScore;
    });
  }
  function helper_11(arg1_37, arg2_19) {
    var value_44 = _.reject(arg1_37.toLowerCase().split(/[\(\)\-\+\[\]\{\}\?\^\$\*\|\.\/\\ ~!@#%&_=:";',<>]+/), function (arg1_38) {
      return arg1_38 == "";
    });
    if (arg2_19 && value_44.length > 1) {
      value_44.push(arg1_37.toLowerCase());
    }
    return value_44;
  }
  function helper_12(arg1_39, arg2_20, arg3_6) {
    var value_45 = 0;
    var value_46 = helper_11(arg1_39, false);
    if (value_46.length == 0) {
      return value_45;
    }
    var items_8 = [];
    _.each(arg3_6, function (arg1_40) {
      if (arg2_20[arg1_40]) {
        items_8 = _.union(items_8, helper_11(arg2_20[arg1_40].toString(), true));
      }
    });
    _.each(value_46, function (arg1_41) {
      var value_47 = 0;
      _.each(items_8, function (arg1_42) {
        var value_48 = helper_13(arg1_41, arg1_42);
        var value_49 = Math.max(arg1_41.length, arg1_42.length);
        var value_50 = 1 - value_48 / value_49;
        value_47 = Math.max(value_47, value_50);
      });
      value_45 = value_47;
    });
    return Math.round(100 * value_45) / 100;
  }
  function helper_13(arg1_43, arg2_21) {
    var length_3 = arg1_43.length;
    var length_4 = arg2_21.length;
    var items_9 = [];
    if (length_3 == 0) return length_4;
    if (length_4 == 0) return length_3;
    for (var value_51 = 0; value_51 <= length_3; (items_9[value_51] = new Array(length_4 + 1), items_9[value_51][0] = value_51++)) ;
    for (var value_52 = 0; value_52 <= length_4; items_9[0][value_52] = value_52++) ;
    for (var value_51 = 1; value_51 <= length_3; value_51++) {
      for (var value_52 = 1; value_52 <= length_4; value_52++) {
        var value_53 = arg2_21[value_52 - 1] == arg1_43[value_51 - 1] ? 0 : 1;
        items_9[value_51][value_52] = Math.min(Math.min(items_9[value_51 - 1][value_52] + 1, items_9[value_51][value_52 - 1] + 1), items_9[value_51 - 1][value_52 - 1] + value_53);
      }
    }
    return items_9[length_3][length_4];
  }
  router.get("/html", rh.requireAuth("/director-readonly"), function (req_6, res_6) {
    res_6.locals.query = req_6.query;
    res_6.render("driver", {
      title: "Search Drivers",
      open: "<*",
      close: "*>",
      data: exports.localDrivers
    });
  });
  exports.addDependentDrivers = function (arg1_44, arg2_22) {
    if (arg2_22.indexOf(arg1_44.name) != -1) return Promise.resolve(); else arg2_22.push(arg1_44.name);
    if (arg1_44.dependencies && !Array.isArray(arg1_44.dependencies)) arg1_44.dependencies = [arg1_44.dependencies];
    if (arg1_44.dependencies) {
      return Promise.map(arg1_44.dependencies, function (arg1_45) {
        arg1_45 = arg1_45.dependency;
        var driverInfo = driverWatcher.getDriverInfo(arg1_45.name);
        if (driverInfo) {
          logger.info("Driver installed: version " + driverInfo.version);
          return Promise.resolve(null);
        } else {
          var value_54;
          var value_55;
          return exports.downloadSolr(arg1_45.name).then(function (value_55Arg) {
            value_55 = value_55Arg;
            return exports.parseDriverFile(value_55);
          }).then(function (value_54Arg) {
            value_54 = value_54Arg;
            return driverWatcher.addDriverFile(value_55);
          }).then(function () {
            return exports.addDependentDrivers(value_54, arg2_22);
          });
        }
      });
    } else {
      return Promise.resolve();
    }
  };
  exports.downloadFromWeb = function (arg1_46) {
    var decodedPath = decodeURI(arg1_46);
    if (decodedPath == arg1_46) arg1_46 = encodeURI(arg1_46);
    return fs.ensureDirAsync(driverTempPath).then(function () {
      return new Promise(function (resolve_2, reject_2) {
        var value_56 = decodeURI(arg1_46).match(/[^\/]*$/)[0];
        var value_57 = Path.join(driverTempPath, value_56);
        logger.info("Downloading driver at " + arg1_46);
        var value_58 = request({
          url: arg1_46,
          encoding: null
        });
        var value_59 = fs.createWriteStream(value_57);
        value_58.on("response", function (arg1_47) {
          if (arg1_47.statusCode >= 400) {
            reject_2(new Error("Response was " + arg1_47.statusCode));
          }
        });
        value_58.on("error", function (arg1_48) {
          logger.error("Error getting driver", arg1_48);
          reject_2(arg1_48);
        });
        value_59.on("error", function (arg1_49) {
          logger.error("Error writing driver", arg1_49);
          reject_2(arg1_49);
        });
        value_59.on("finish", function () {
          logger.info("Finished downloading driver at " + arg1_46 + " to " + value_57);
          resolve_2(value_57);
        });
        value_58.pipe(value_59);
      });
    });
  };
  var callback = function (arg1_50) {
    return rh.parser.toJson("<xml>" + arg1_50 + "</xml>", {
      sanitize: false,
      object: true,
      coerce: true,
      unescapeEverything: true,
      excludeTags: rh.ItemExcludeTags
    }).xml.devicedata;
  };
  exports.parseDriverFile = function (arg1_51) {
    var value_60 = arg1_51.substr(-4).toLowerCase();
    if (value_60 == ".c4z") {
      return driverWatcher.getC4zDriverXml(arg1_51).then(function (arg1_52) {
        return callback(arg1_52);
      });
    } else {
      return fs.readFileAsync(arg1_51, "utf8").then(function (arg1_53) {
        return callback(arg1_53);
      });
    }
  };
  exports.downloadSolr = function (arg1_54) {
    var value_61 = url.parse(driverServiceUrl);
    value_61.path = undefined;
    value_61.pathname = undefined;
    delete value_61.path;
    delete value_61.pathname;
    var value_62 = encodeURI(value_61.format() + "/" + arg1_54);
    return exports.downloadFromWeb(value_62);
  };
  function helper_14(arg1_55) {
    return (/\.c4[iz]$/).test(arg1_55);
  }
  function helper_15(idArg, arg2_23, arg3_7) {
    var value_63 = null;
    var value_64 = Promise.promisify(director.sendDeviceCommand);
    return value_64(idArg, "GET_MOUNT_INFO_EX", {}).then(function (arg1_56) {
      value_63 = rh.parser.toJson(arg1_56, {
        sanitize: false,
        object: true
      }).c4soap.mount_info;
      if (!value_63) value_63 = {};
      value_63.id = idArg;
      var value_65 = director.ItemTableIndexedByDevice[idArg];
      if (value_65 != null) {
        value_63.name = value_65.name;
      }
      logger.info("online/offline:", value_63.online);
      if (typeof value_63.online == "undefined") {
        value_63.online = false;
      } else {
        value_63.online = rh.stringToBoolean(value_63.online);
      }
      if (value_63.online) {
        var value_66;
        if (value_63.mount.indexOf("/internal") == 0 || value_63.mount.indexOf("/media") == 0) {
          value_66 = Path.join("/mnt", value_63.mount, arg2_23);
        } else {
          if (fs.existsSync("/mnt/media")) {
            value_66 = Path.join("/mnt/media", value_63.mount, arg2_23);
          } else {
            value_66 = Path.join("/media", value_63.mount, arg2_23);
          }
        }
        logger.info("Looking at usb path " + value_66);
        if (process.platform == "darwin") {
          value_66 = Path.join("/Volumes/media", value_63.mount, arg2_23);
          if (!fs.existsSync(value_66)) {
            value_66 = Path.join("/Volumes/media-1", value_63.mount, arg2_23);
          }
          if (!fs.existsSync(value_66)) {
            logger.error("Unable to access remote usb share from controller.  Please mount controller's media share.");
          }
        }
        value_63.localPath = value_66.substr(0, value_66.length - arg2_23.length);
        value_63.filesPath = value_66;
        return fs.readdirAsync(value_66);
      } else {
        return [];
      }
    }).map(function (arg1_57) {
      var value_67 = fs.statSync(Path.join(value_63.filesPath, arg1_57));
      if (value_67 && arg1_57[0] != "." && (value_67.isDirectory() || arg3_7(arg1_57))) {
        return {
          name: arg1_57,
          size: value_67.size,
          modified: value_67.mtime.toJSON(),
          is_dir: value_67.isDirectory()
        };
      }
    }).filter(function (arg1_58) {
      return arg1_58 != null;
    }).then(function (filesArg) {
      value_63.files = filesArg;
      return value_63;
    });
  }
  function helper_16(arg1_59, arg2_24) {
    var value_68 = sift({
      proxy: "control4_usb_mediastorage"
    }, director.ItemTable);
    if (value_68.length == 0) {
      arg2_24("No usb device present.");
    }
    var items_10 = [];
    async.eachSeries(value_68, function (arg1_60, arg2_25) {
      helper_15(arg1_60.id, "", arg1_59).then(function (arg1_61) {
        arg1_61.minimumOSVersion = getMinimumOsVersion(arg1_60.filename);
        items_10.push(arg1_61);
      }).then(arg2_25).catch(function (error_5) {
        var value_69 = "Error accessing media device id: " + arg1_60.id + ". Error was: " + error_5.toString();
        logger.info(value_69);
        arg2_25(value_69);
      });
    }, function (arg1_62, arg2_26) {
      if (arg1_62) {
        arg2_24(arg1_62);
      } else {
        arg2_24(null, items_10);
      }
    });
  }
  function helper_17(arg1_63, arg2_27) {
    var value_70 = arg1_63.split(/\//);
    value_70 = value_70[value_70.length - 1];
    var value_71 = {
      path: arg1_63,
      file: value_70,
      name: arg2_27.name,
      model: arg2_27.model,
      manufacturer: arg2_27.manufacturer,
      control: arg2_27.control,
      controlMethod: arg2_27.controlMethod,
      creator: arg2_27.creator
    };
    if (arg2_27.search_type) value_71.searchType = [arg2_27.search_type];
    if (arg2_27.search_types) value_71.searchType = arg2_27.search_types.type;
    value_71.proxy = [];
    if (arg2_27.proxies && arg2_27.proxies.proxy) {
      if (!Array.isArray(arg2_27.proxies.proxy)) arg2_27.proxies.proxy = [arg2_27.proxies.proxy];
      for (var value_72 = 0; value_72 < arg2_27.proxies.proxy.length; value_72++) {
        var value_73;
        if (arg2_27.proxies.proxy[value_72].$t) value_73 = arg2_27.proxies.proxy[value_72].$t; else value_73 = arg2_27.proxies.proxy[value_72];
        if (value_71.proxy.indexOf(value_73) == -1) value_71.proxy.push(value_73);
      }
    } else if (arg2_27.proxy) {
      if (arg2_27.proxy.$t) value_71.proxy = [arg2_27.proxy.$t]; else value_71.proxy = [arg2_27.proxy];
    }
    return value_71;
  }
  router.get("/usb", rh.requireAuth("/director-readonly"), function (req_7, res_7) {
    var PATH_2 = req_7.query.PATH;
    if (PATH_2) {
      var value_74 = PATH_2.substr(-4).toLowerCase();
      if (value_74 == ".c4i" || value_74 == ".c4z") {
        exports.parseDriverFile(PATH_2).then(function (arg1_64) {
          var value_75 = helper_17(PATH_2, arg1_64);
          value_75.minimumOSVersion = getMinimumOsVersion(value_75.file);
          res_7.send(value_75);
        }).catch(function (error_6) {
          res_7.status(400).send({
            error: error_6.message
          });
        });
      }
    } else {
      helper_16(helper_14, function (arg1_65, arg2_28) {
        if (arg1_65) {
          res_7.status(400).send({
            error: arg1_65
          });
          return;
        }
        res_7.send(arg2_28);
      });
    }
  });
  router.get("/usb/:id([0-9]+)", rh.requireAuth("/director-readonly"), function (req_8, res_8) {
    var value_76 = "";
    if (req_8.query.PATH) value_76 = req_8.query.PATH;
    var value_77 = director.ItemTableIndexedByDevice[Number(req_8.params.id)];
    if (!value_77 || value_77.proxy != "control4_usb_mediastorage") {
      res_8.status(404).send({
        error: "Device ID not found or not a USB device"
      });
      return;
    }
    helper_15(req_8.params.id, value_76, helper_14).then(function (arg1_66) {
      res_8.send(arg1_66);
    }).catch(function (error_7) {
      res_8.status(400).send({
        error: error_7.toString()
      });
    });
  });
  router.post("/file", rh.requireAuth("/director"), function (req_9, res_9) {
    var filepath_2 = req_9.body.filepath;
    driverWatcher.addDriverFile(filepath_2).then(function () {
      res_9.send({
        status: "installed to controller driver database"
      });
    }).catch(function (error_8) {
      res_9.status(400).send({
        error: error_8
      });
    });
  });
  router.post("/net", rh.requireAuth("/director"), function (req_10, res_10) {
    var url_2 = req_10.body.url;
    if (url_2) {
      exports.downloadFromWeb(url_2).then(function (arg1_67) {
        return exports.parseDriverFile(arg1_67);
      }).then(function (arg1_68) {
        res_10.send(arg1_68);
      }).catch(function (error_9) {
        res_10.status(400).send({
          error: error_9.message
        });
      });
    } else {
      res_10.status(400).send({
        error: "must supply a url"
      });
    }
  });
  router.get("/external/html", rh.requireAuth("/director-readonly"), function (req_11, res_11) {
    res_11.locals.query = req_11.query;
    res_11.render("addUsb", {
      open: "<*",
      close: "*>"
    });
  });
  function helper_18(arg1_69, arg2_29) {
    var value_78 = {
      url: "https://api.dropboxapi.com/2/files/list_folder/continue",
      headers: {
        Authorization: "Bearer " + arg1_69
      },
      json: {
        cursor: arg2_29
      }
    };
    var items_11 = [];
    return request.postAsync(value_78).then(function (arg1_70) {
      items_11 = items_11.concat(arg1_70.body.entries);
      if (arg1_70.body.has_more) {
        return helper_18(arg1_69, arg1_70.body.cursor).then(function (arg1_71) {
          items_11 = items_11.concat(arg1_71);
        });
      } else return;
    }).then(function () {
      return items_11;
    });
  }
  router.get("/dropbox", rh.requireAuth("/director-readonly"), function (req_12, res_12) {
    var DROPBOX_TOKEN_2 = req_12.query.DROPBOX_TOKEN;
    var PATH_3 = req_12.query.PATH;
    if (!DROPBOX_TOKEN_2) {
      res_12.status(400).send({
        error: "No token supplied"
      });
      return;
    }
    var value_79 = false;
    if (req_12.query.V2) value_79 = true;
    if (!PATH_3) {
      PATH_3 = "/Control4/Drivers";
    }
    if (PATH_3 == "/") PATH_3 = "";
    var value_80 = {
      url: "https://api.dropboxapi.com/2/files/list_folder",
      headers: {
        Authorization: "Bearer " + DROPBOX_TOKEN_2
      },
      json: {
        path: PATH_3
      }
    };
    request.postAsync(value_80).then(function (arg1_72) {
      var body_2 = arg1_72.body;
      if (body_2 && body_2.error && body_2.error.length > 0) {
        res_12.status(arg1_72.statusCode).send({
          error: body_2.error
        });
        return;
      }
      var items_12 = [];
      if (body_2 && body_2.entries) {
        Promise.resolve().then(function () {
          items_12 = items_12.concat(body_2.entries);
          if (body_2.has_more == true) {
            return helper_18(DROPBOX_TOKEN_2, body_2.cursor).then(function (arg1_73) {
              items_12 = items_12.concat(arg1_73);
              return;
            });
          } else {
            if (arg1_72.statusCode == 200) return; else throw new Error("Unable to list_folder on dropbox. Status ", arg1_72.statusCode);
          }
        }).then(function () {
          if (value_79) {
            items_12.map(arg1_74 => {
              arg1_74.minimumOSVersion = getMinimumOsVersion(arg1_74.name);
            });
            res_12.status(200).send(items_12);
          } else {
            var items_13 = [];
            _.each(items_12, function (arg1_75) {
              items_13.push({
                is_dir: arg1_75[".tag"] === "folder" ? true : false,
                path: arg1_75.path_display,
                size: arg1_75.size,
                modified: arg1_75.server_modified,
                minimumOSVersion: getMinimumOsVersion(arg1_75.name)
              });
            });
            res_12.status(200).send(items_13);
          }
        }).catch(function (error_10) {
          res_12.status(400).send({
            error: error_10.message
          });
        });
      } else if (body_2.error_summary && body_2.error_summary.indexOf("path/not_folder/") == -1) {
        res_12.status(400).send({
          error: body_2.error_summary
        });
      }
      var value_81 = PATH_3.substr(-4).toLowerCase();
      if (body_2.error_summary) {
        if (body_2.error_summary.indexOf("path/not_folder/") != -1 && (value_81 == ".c4i" || value_81 == ".c4z")) {
          fs.ensureDirAsync(driverTempPath).then(function () {
            var value_82 = PATH_3.split(/\//);
            value_82 = value_82[value_82.length - 1];
            var value_83 = {
              url: "https://content.dropboxapi.com/2/files/download",
              headers: {
                Authorization: "Bearer " + DROPBOX_TOKEN_2,
                "Dropbox-API-Arg": JSON.stringify({
                  path: PATH_3
                })
              }
            };
            var value_84 = Path.join(driverTempPath, value_82);
            request.post(value_83).pipe(fs.createWriteStream(value_84)).on("close", function () {
              exports.parseDriverFile(value_84).then(function (arg1_76) {
                var value_85 = helper_17(value_84, arg1_76);
                value_85.minimumOSVersion = getMinimumOsVersion(value_82);
                res_12.send(value_85);
              }).catch(function (error_11) {
                res_12.status(400).send({
                  error: error_11
                });
              });
            });
          });
        } else {
          res_12.status(400).send({
            error: "Requested file is not a driver or a folder"
          });
        }
      }
    });
  });
}
const getMinimumOsVersion = arg1_77 => {
  const value_86 = arg1_77.substr(-4).toLowerCase();
  if (value_86 !== ".c4i" && value_86 !== ".c4z") {
    return logger.error("Can't get minimum OS version, because of invalid filename: " + arg1_77);
  }
  const driverInfo_2 = driverWatcher.getDriverInfo(arg1_77);
  return driverInfo_2 && driverInfo_2.minimumOSVersion;
};
