// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var ph = require("./programmingHelper");
var stats = require("./stats");
var http = require("http");
var fs = require("fs");
var sift = require("sift");
var Promise = require("bluebird");
var Joi = require("joi");
var request = Promise.promisifyAll(require("request"));
var NodeCache = require("node-cache");
var director = null;
var sysman = null;
var ev = null;
var logger = null;
var config = null;
var updateService = null;
var itemsRoutes = null;
var dashboardConvenience = null;
var brokerOauth = null;
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  brokerOauth = require("./brokerOauth.js");
  dashboardConvenience = require("./dashboardConvenience.js");
  setupRoutes();
  return router;
};
function checkHistoryAgent(arg1, arg2, arg3) {
  var value_2 = director.Items.projectItems.find({
    control: "control4_agent_history"
  })[0];
  if (!value_2) {
    arg2.status(404).send({
      error: "No History agent present."
    });
    return;
  }
  if (!arg1.locals) arg1.locals = {};
  arg1.locals.deviceId = value_2.id;
  arg1.locals.projItem = value_2;
  arg3();
}
exports.getHistoryQuery = function (arg1_2) {
  return new Promise(function (resolve_2, reject_2) {
    var value_3 = director.Items.projectItems.find({
      control: "control4_agent_history"
    })[0];
    var value_4 = null;
    if (!value_3) {
      reject_2(new Error("No History Agent Present."));
    }
    if (arg1_2.datefrom) {
      if (isNaN(arg1_2.datefrom)) {
        logger.info("parsing date " + arg1_2.datefrom);
        arg1_2.begin_timestamp = Date.parse(arg1_2.datefrom).toString();
      } else arg1_2.begin_timestamp = arg1_2.datefrom;
    }
    if (arg1_2.dateto) {
      if (isNaN(arg1_2.dateto)) {
        logger.info("parsing date " + arg1_2.dateto);
        arg1_2.end_timestamp = Date.parse(arg1_2.dateto).toString();
      } else arg1_2.end_timestamp = arg1_2.dateto;
    }
    var value_5 = {
      SUBCATEGORY: {
        type: "STRING",
        value: arg1_2.subcategory || undefined
      },
      SEVERITY: {
        type: "STRING",
        value: arg1_2.severity || undefined
      },
      TYPE: {
        type: "STRING",
        value: arg1_2.type || undefined
      },
      DEVICE_ID: {
        type: "STRING",
        value: arg1_2.device_ids || undefined
      },
      FULLY_QUALIFIED_NAME: {
        type: "STRING",
        value: arg1_2.name || undefined
      },
      CATEGORY: {
        type: "STRING",
        value: arg1_2.category || undefined
      },
      END_TS: {
        type: "STRING",
        value: arg1_2.end_timestamp || "0"
      },
      BEGIN_TS: {
        type: "STRING",
        value: arg1_2.begin_timestamp || "0"
      },
      INCLUDE_METADATA: {
        type: "BOOLEAN",
        value: arg1_2.include_metadata || false
      },
      METADATA_NAMES: {
        type: "STRING",
        value: arg1_2.metadata_names || undefined
      }
    };
    for (const value_7 in value_5) {
      if (typeof value_5[value_7].value == "undefined") delete value_5[value_7];
    }
    var value_6 = director.onDataToUIWithTimeout(value_3.id, function (arg1_3) {
      var result_set_ready_2 = arg1_3.data.result_set_ready;
      if (result_set_ready_2 && result_set_ready_2.query_id == value_4) {
        logger.info("History Query complete with result: ", arg1_3.data);
        resolve_2(result_set_ready_2);
        value_6({
          clear: true,
          removeListener: true
        });
      }
    }, function (arg1_4) {
      reject_2({
        error: "Error getting history agent query (" + arg1_4.message + ")"
      });
    }, 10000);
    return director.sendDeviceCommandPromise(value_3.id, "BEGIN_QUERY_EVENTS", value_5).then(function (arg1_5) {
      if (arg1_5.indexOf("error_response") != -1) {
        return Promise.reject("Error: " + rh.trimResponseXMLArray(arg1_5, "error_response.error_code"));
      }
      value_4 = rh.trimResponseXMLArray(arg1_5, "begin_query_response.query_id");
    });
  });
};
var HistoryMetadataResultsCache = new NodeCache({
  stdTTL: 120,
  checkperiod: 10
});
function appendMediaMetadata(arg1_6, arg2_2) {
  var items_2 = [];
  var value_8 = {};
  var value_9;
  function helper(arg1_7) {
    var metadata_collection = arg1_7.metadata["metadata-collection"];
    if (!Array.isArray(metadata_collection)) metadata_collection = [metadata_collection];
    value_8[arg1_7.uuid].metadata["metadata-collection"] = metadata_collection;
    value_8[arg1_7.uuid].metadata["media-converter-status"] = arg1_7.status;
    value_8[arg1_7.uuid].metadata.expiresAtTimestamp = HistoryMetadataResultsCache.getTtl(arg1_7.uuid);
  }
  for (let value_10 of arg1_6) {
    if (value_10.metadata && value_10.metadata.media_upload_status == "succeeded") {
      let value_11 = HistoryMetadataResultsCache.get(value_10.uuid);
      value_8[value_10.uuid] = value_10;
      let value_12 = (HistoryMetadataResultsCache.getTtl(value_10.uuid) - Date.now()) / 60000;
      if (!value_11 || value_12 < 1 || value_12 < arg2_2) {
        items_2.push(value_10.uuid);
        value_9 = value_10.metadata.uploaded_media_href;
        stats.increment("historyAgentCloudMediaMetadataEntryRequested");
      } else {
        logger.info("Media metadata cache hit.  URL expires in " + value_12 * 60 + " seconds");
        helper(value_11);
      }
    }
  }
  let callback = function (arg1_8) {
    for (let value_13 of items_2) {
      helper({
        metadata: {
          "metadata-collection": []
        },
        uuid: value_13,
        status: arg1_8
      });
    }
  };
  if (value_9 && items_2.length > 0) {
    logger.info("Requesting media metadata from webservices for " + items_2.length + " uuids");
    return brokerOauth.token().then(function (arg1_9) {
      var value_14 = {
        url: value_9,
        headers: {
          Authorization: "Bearer " + arg1_9.token,
          "Content-Type": "application/json"
        },
        json: true,
        body: {
          resource: {
            "expiration-time-minutes": arg2_2 + 5,
            uuids: items_2
          }
        },
        timeout: 60000
      };
      return request.postAsync(value_14).then(arg1_10 => {
        let code_2 = arg1_10.body.code;
        if (code_2) {
          const value_17 = "Error returned from media service" + JSON.stringify(arg1_10.body);
          logger.error(value_17);
          callback(value_17);
        }
        let uuids_2 = arg1_10.body.uuids;
        let value_15 = Date.parse(arg1_10.body["expiration-time"]);
        let value_16 = Math.floor(value_15 - Date.now()) / 1000;
        if (uuids_2) {
          if (!Array.isArray(uuids_2)) uuids_2 = [uuids_2];
          logger.info("Received media metadata from webservices for " + uuids_2.length + " uuids, expiring in " + value_16 + " seconds.");
          for (let value_18 of uuids_2) {
            if (value_18.status == "complete" || value_18.status == "complete-assumed" || value_18.status == "failure") {
              HistoryMetadataResultsCache.set(value_18.uuid, value_18, value_16);
            }
            helper(value_18);
          }
        } else {
          const value_19 = "Did not receive valid response from web services for media metadata." + JSON.stringify(arg1_10.body);
          logger.error(value_19);
          callback(value_19);
        }
      });
    }).catch(function (error_2) {
      const value_20 = "Error getting metadata from webservices " + JSON.stringify(error_2);
      stats.sendJsonText("history_agent_appendMediaMetadata", JSON.stringify(value_20), "o");
      callback(value_20);
    });
  }
  return Promise.resolve();
}
exports.getNextEvents = function (arg1_11, arg2_3, arg3_2, arg4) {
  arg4 = Number(arg4);
  if (!arg4 || arg4 <= 5) arg4 = 5;
  return new Promise(function (resolve_3, reject_3) {
    var value_21 = director.Items.projectItems.find({
      control: "control4_agent_history"
    })[0];
    if (!value_21) {
      reject_3(new Error("No History Agent Present."));
    }
    var value_22 = {
      QUERY_ID: arg1_11.query_id,
      LENGTH: {
        type: "INTEGER",
        value: arg2_3
      },
      OFFSET: {
        type: "INTEGER",
        value: arg3_2
      }
    };
    return director.sendDeviceCommandPromise(value_21.id, "GET_NEXT_EVENTS", value_22).then(function (arg1_12) {
      var value_23 = rh.trimResponseXMLArray(arg1_12, "historical_events", "event");
      if ((!value_23 || value_23.length == 0) && arg1_12.indexOf("Not found") != -1) {
        logger.info("query id removed already.");
      }
      var value_24 = {};
      value_24.totalEvents = arg1_11.result_set_size;
      value_24.query_id = arg1_11.query_id;
      var items_3 = [];
      for (let value_26 of value_23) {
        if (value_26.time_stamp) value_26.event_time = new Date(value_26.time_stamp).toString();
        if (value_26.metadata && value_26.metadata.media_upload_status == "succeeded") {
          items_3.push(value_26);
        }
        var value_25 = director.ItemTableIndexedByDevice[value_26.device_id];
        value_26.device_name = "unknown";
        if (value_25) {
          value_26.device_name = value_25.name;
          value_26.room_id = value_25.roomId;
          value_26.room_name = value_25.roomName;
          value_26.device_first_proxy = value_25.firstProxy;
          value_26.device_type = value_25.type;
        }
      }
      if (items_3.length > 0) {
        appendMediaMetadata(items_3, arg4).then(function () {
          value_24.events = value_23;
          resolve_3(value_24);
        }).catch(function (error_3) {
          stats.sendJsonText("history_agent_getNextEvents", JSON.stringify(error_3), "o");
          reject_3(error_3);
        });
      } else {
        value_24.events = value_23;
        resolve_3(value_24);
      }
    }).then(function (arg1_13) {
      return director.sendDeviceCommandPromise(value_21.id, "END_QUERY", {
        QUERY_ID: arg1_11.query_id
      }).then(function () {
        return arg1_13;
      });
    });
  });
};
var cmds = [];
var HistorySearchCache = new NodeCache({
  stdTTL: 100,
  checkperiod: 10
});
HistorySearchCache.on("expired", function (arg1_14) {
  logger.info("expired ", arg1_14, " from history search cache");
});
exports.getHistoryDeviceQuery = function (req) {
  return new Promise(function (resolve_4, reject_4) {
    var value_27 = director.Items.projectItems.find({
      control: "control4_agent_history"
    })[0];
    var value_28 = null;
    if (!value_27) {
      reject_4(new Error("No History Agent Present."));
    }
    if (req.datefrom) {
      if (isNaN(req.datefrom)) {
        logger.info("parsing date " + req.datefrom);
        req.begin_timestamp = Date.parse(req.datefrom).toString();
      } else req.begin_timestamp = req.datefrom;
    }
    if (req.dateto) {
      if (isNaN(req.dateto)) {
        logger.info("parsing date " + req.dateto);
        req.end_timestamp = Date.parse(req.dateto).toString();
      } else req.end_timestamp = req.dateto;
    }
    var value_29 = {
      SEVERITY: {
        type: "STRING",
        value: req.severity || undefined
      },
      BEGIN_TS: {
        type: "STRING",
        value: req.begin_timestamp || "0"
      },
      END_TS: {
        type: "STRING",
        value: req.end_timestamp || "0"
      },
      INCLUDE_METADATA: {
        type: "STRING",
        value: req.include_metadata || undefined
      },
      METADATA_NAMES: {
        type: "STRING",
        value: req.metadata_names || undefined
      },
      QUERY: ""
    };
    for (const value_31 in value_29) {
      if (typeof value_29[value_31].value == "undefined") delete value_29[value_31];
    }
    let value_32 = "";
    if (req.query && req.query.length > 0) {
      value_32 += "<query><devices>";
      for (const value_33 of req.query) {
        value_32 += "<device device_id=\"" + value_33.device_id + "\">";
        if (value_33.categories) value_32 += "<categories>" + value_33.categories + "</categories>";
        if (value_33.subcategories) value_32 += "<subcategories>" + value_33.subcategories + "</subcategories>";
        if (value_33.types) value_32 += "<types>" + value_33.types + "</types>";
        value_32 += "</device>";
      }
      value_32 += "</devices></query>";
    }
    value_29.QUERY = value_32;
    var value_30 = director.onDataToUIWithTimeout(value_27.id, function (arg1_15) {
      var result_set_ready_3 = arg1_15.data.result_set_ready;
      if (result_set_ready_3 && result_set_ready_3.query_id == value_28) {
        logger.info("History Query complete with result: ", arg1_15.data);
        value_30({
          clear: true,
          removeListener: true
        });
        resolve_4(result_set_ready_3);
      }
    }, function (arg1_16) {
      reject_4({
        error: "Error getting history agent query (" + arg1_16.message + ")"
      });
    }, 10000);
    return director.sendDeviceCommandPromise(value_27.id, "BEGIN_QUERY_DEVICE_EVENTS", value_29).then(function (arg1_17) {
      if (arg1_17.indexOf("error_response") != -1) {
        return Promise.reject("Error: " + rh.trimResponseXMLArray(arg1_17, "error_response.error_code"));
      }
      value_28 = rh.trimResponseXMLArray(arg1_17, "begin_query_response.query_id");
    });
  });
};
function setupRoutes() {
  dashboardConvenience.registerDashboardTile({
    name: "HistoryAgent",
    desc: "History agent events",
    params: {
      rpp: "Events per page to return",
      page: "Page of events to return",
      severity: "Event severity (Info/Warn/Error)",
      type: "Ex: Zone Opened, Zone Closed, Light Level Changed, Closed, ALL_ON, etc.",
      name: "Fully qualified name of device/scene/agent",
      category: "Driver/Security/etc",
      subcategory: "Event/Zone/etc",
      dateFrom: "Most recent date querying log; in unixtime ms or ISO8061",
      dateTo: "Oldest timestamp to return"
    },
    handler: function (arg1_18) {
      var value_34 = 20;
      var value_35 = 0;
      if (arg1_18.rpp) {
        value_34 = arg1_18.rpp;
        if (!isNaN(arg1_18.page)) value_35 = value_34 * (arg1_18.page - 1);
      }
      return exports.getHistoryQuery(arg1_18).then(function (arg1_19) {
        if (arg1_19.result_set_size > 0) {
          return exports.getNextEvents(arg1_19, value_34, value_35);
        } else {
          return Promise.resolve({});
        }
      }).then(function (arg1_20) {
        return arg1_20.events;
      });
    }
  });
  router.get("", checkHistoryAgent, rh.requireAuth("/director-readonly"), function (req_2, res) {
    var value_36 = {};
    var keys_2 = Object.keys(req_2.query);
    for (var value_37 = 0; value_37 < keys_2.length; value_37++) {
      var value_38 = keys_2[value_37];
      value_36[value_38.toLowerCase()] = req_2.query[value_38];
    }
    var value_39 = 20;
    var value_40 = 0;
    if (value_36.rpp) {
      value_39 = value_36.rpp;
      if (!isNaN(value_36.page)) value_40 = value_39 * (value_36.page - 1);
    }
    exports.getHistoryQuery(value_36).then(function (arg1_21) {
      return exports.getNextEvents(arg1_21, value_39, value_40, req_2.query.MEDIAEXPIRATIONMINUTES);
    }).then(function (arg1_22) {
      res.send(arg1_22);
    }).catch(function (error_4) {
      res.status(400).send({
        error: error_4
      });
    });
  });
  router.get("/properties", rh.requireAuth("/director-readonly"), checkHistoryAgent, function (req_3, res_2) {
    director.sendDeviceCommandPromise(req_3.locals.deviceId, "GET_PROPERTIES", {}).then(function (arg1_23) {
      var value_41 = rh.trimResponseXMLArray(arg1_23, "history_properties");
      var value_42 = {};
      value_42.storageWindow = value_41.storage_days;
      value_42.maxRecords = value_41.storage_max_records;
      value_42.maxResult = value_41.max_result_set_size;
      value_42.max_concurrent_queries = value_41.maxQueries;
      value_42.recordSystemEvents = value_41.record_system_events;
      res_2.send(value_42);
    });
  });
  router.put("/devicequery", checkHistoryAgent, rh.requireAuth("/director-readonly"), function (req_4, res_3) {
    var value_43 = {};
    var keys_3 = Object.keys(req_4.query);
    for (var value_44 = 0; value_44 < keys_3.length; value_44++) {
      var value_45 = keys_3[value_44];
      value_43[value_45.toLowerCase()] = req_4.query[value_45];
    }
    if (req_4.body) value_43.query = req_4.body;
    var value_46 = 20;
    var value_47 = 0;
    if (value_43.rpp) {
      value_46 = value_43.rpp;
      if (!isNaN(value_43.page)) value_47 = value_46 * (value_43.page - 1);
    }
    exports.getHistoryDeviceQuery(value_43).then(function (arg1_24) {
      return exports.getNextEvents(arg1_24, value_46, value_47, req_4.query.MEDIAEXPIRATIONMINUTES);
    }).then(function (arg1_25) {
      res_3.send(arg1_25);
    }).catch(function (error_5) {
      res_3.status(400).send({
        error: error_5.message
      });
    });
  });
  router.post("/properties", rh.requireAuth("/director-readonly"), checkHistoryAgent, function (req_5, res_4) {
    var body_2 = req_5.body;
    var items_4 = [];
    _.each(Object.keys(body_2), function (arg1_26) {
      if (arg1_26 == "storageWindow") {
        items_4.push(director.sendDeviceCommandPromise(req_5.locals.deviceId, "SET_STORAGE_DAYS", {
          COUNT: body_2[arg1_26].toString()
        }));
      } else if (arg1_26 == "maxRecords") {
        items_4.push(director.sendDeviceCommandPromise(req_5.locals.deviceId, "SET_STORAGE_MAX_RECORDS", {
          COUNT: body_2[arg1_26].toString()
        }));
      } else if (arg1_26 == "maxResult") {
        items_4.push(director.sendDeviceCommandPromise(req_5.locals.deviceId, "SET_MAX_RESULT_SIZE", {
          SIZE: body_2[arg1_26].toString()
        }));
      } else if (arg1_26 == "maxQueries") {
        items_4.push(director.sendDeviceCommandPromise(req_5.locals.deviceId, "SET_MAX_CONCURRENT_QUERIES", {
          COUNT: body_2[arg1_26].toString()
        }));
      } else if (arg1_26 == "recordSystemEvents") {
        items_4.push(director.sendDeviceCommandPromise(req_5.locals.deviceId, "SET_RECORD_SYSTEM_EVENTS", {
          RECORD_EVENTS: body_2[arg1_26].toString()
        }));
      }
    });
    Promise.all(items_4).then(function () {
      res_4.send({});
    }).catch(function (error_6) {
      res_4.status(400).send({
        error: error_6.message
      });
    });
  });
  router.post("/events", rh.requireAuth("/director-readonly"), checkHistoryAgent, function (req_6, res_5) {
    var value_48 = Joi.array().items(Joi.object().keys({
      severity: Joi.string().required(),
      device_id: Joi.number(),
      fully_qualified_name: Joi.string(),
      description: Joi.string(),
      category: Joi.string().required(),
      subcategory: Joi.string(),
      type: Joi.string().required(),
      metadata: Joi.object()
    }));
    var value_49 = Joi.validate(req_6.body, value_48);
    if (value_49.error) {
      res_5.status(400).send({
        error: value_49.error.message
      });
      return;
    }
    var items_5 = [];
    for (let value_51 of req_6.body) {
      var value_50 = {};
      for (const value_52 in value_51) {
        if (value_52 != "metadata") value_50[value_52.toUpperCase()] = value_51[value_52];
      }
      items_5.push(director.sendDeviceCommandPromise(req_6.locals.deviceId, "RECORD_HISTORICAL_EVENT", value_50).then(arg1_27 => {
        let value_53 = rh.trimResponseXMLArray(arg1_27, "uuid");
        let items_6 = [];
        for (const value_54 in value_51.metadata) {
          items_6.push(director.sendDeviceCommandPromise(req_6.locals.deviceId, "SET_METADATA_ON_RECORD", {
            RECORD_UUID: value_53,
            METADATA_NAME: value_54,
            METADATA_VALUE: value_51.metadata[value_54]
          }));
        }
        return Promise.all(items_6);
      }));
    }
    Promise.all(items_5).then(function () {
      res_5.send({});
    }).catch(function (error_7) {
      res_5.status(400).send({
        error: error_7.message
      });
    });
  });
  router.get("/commands", rh.requireAuth("/director-readonly"), rh.parseQ, checkHistoryAgent, ph.getItemCommandsReq);
  router.post("/commands", rh.requireAuth("/director-readonly"), checkHistoryAgent, itemsRoutes.getCommandParameters, itemsRoutes.sendItemCommand);
}
