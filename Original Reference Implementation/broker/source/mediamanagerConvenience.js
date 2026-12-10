// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var _ = require("lodash");
var rh = require("./routeHelper");
var smbclient = require("./smbclient");
var path = require("path");
var Promise = require("bluebird");
var fs = require("fs");
var request = require("request");
var requestPromise = Promise.promisify(request);
var mediaWS = require("./mediaWS");
mediaWS.init();
var director = null;
var sysman = null;
var itemsRoutes = null;
var ev = null;
var logger = null;
var config = null;
var updateService = null;
var router = require("express").Router();
exports.init = function () {
  ev = require("./eventSubscriptions");
  director = require("./director");
  itemsRoutes = require("./itemsRoutes");
  sysman = require("./sysman");
  logger = require("./logger");
  config = require("./config");
  return setupRoutes();
};
function setupRoutes() {
  router.get("/media_providers/:iddevice", rh.requireAuth("/director-readonly"), function (req, res) {
    var ZIP_2 = req.query.ZIP;
    if (!ZIP_2) {
      res.status(400).send({
        error: "ZIP parameter must be set or the project must have a default zipcode."
      });
      return;
    }
    var value_3 = director.ItemTableIndexedByDevice[req.params.iddevice];
    if (!value_3) {
      res.status(400).send({
        error: "Device ID " + req.params.iddevice + " does not exist in the project."
      });
      return;
    }
    var broadcast_search_type_2 = value_3.capabilities.broadcast_search_type;
    if (!broadcast_search_type_2) {
      res.status(400).send({
        error: value_3.name + " does not have a valid broadcast search type."
      });
      return;
    }
    var value_4 = null;
    if (mediaWS.broadcastSearchTypesV2[broadcast_search_type_2]) {
      mediaWS.createClient(function (arg1, arg2) {
        if (arg1) {
          res.status(500).send({
            error: arg1
          });
          return;
        }
        arg2.GetLineups({
          zipCode: ZIP_2,
          lineupType: mediaWS.broadcastSearchTypesV2[broadcast_search_type_2]
        }, function (arg1_2, arg2_2) {
          if (arg1_2) {
            res.status(500).send({
              error: "Error getting lineups (V2): " + arg1_2.message,
              details: arg1_2.stack
            });
            return;
          }
          if (arg2_2.GetLineupsResult.ErrorCode == 0) {
            res.send(rh.getDerefValue("GetLineupsResult.Lineups.Lineup", arg2_2, true));
          } else {
            res.status(400).send({
              error: arg2_2.GetLineupsResult.ErrorDescription
            });
          }
        });
      });
    } else if (mediaWS.broadcastSearchTypesV1[broadcast_search_type_2]) {
      mediaWS.createClientV1(function (arg1_3, arg2_3) {
        if (arg1_3) {
          res.status(500).send({
            error: arg1_3
          });
          return;
        }
        arg2_3.GetLineups({
          ZipCode: ZIP_2,
          Type: broadcast_search_type_2
        }, function (arg1_4, arg2_4) {
          if (arg1_4) {
            res.status(500).send({
              error: "Error getting lineups (V1): " + arg1_4.message,
              details: arg1_4.stack
            });
            return;
          }
          if (arg2_4.GetLineupsResult.ErrorCode == 0) {
            res.send(rh.getDerefValue("GetLineupsResult.Lineups.Lineup", arg2_4, true));
          } else {
            res.status(400).send({
              error: arg2_4.GetLineupsResult.ErrorDescription
            });
          }
        });
      });
    } else {
      res.status(400).send({
        error: value_3.name + " has an invalid broadcast search type. (" + broadcast_search_type_2 + ")"
      });
    }
  });
  router.get("/media_providers/:iddevice/:lineupid", rh.requireAuth("/director-readonly"), function (req_2, res_2) {
    var value_5 = director.ItemTableIndexedByDevice[req_2.params.iddevice];
    if (!value_5) {
      res_2.status(400).send({
        error: "Device ID " + req_2.params.iddevice + " does not exist in the project."
      });
      return;
    }
    var broadcast_search_type_3 = value_5.capabilities.broadcast_search_type;
    if (!broadcast_search_type_3) {
      res_2.status(400).send({
        error: value_5.name + " does not have a valid broadcast search type."
      });
      return;
    }
    var value_6 = null;
    if (mediaWS.broadcastSearchTypesV2[broadcast_search_type_3]) {
      mediaWS.createClient(function (arg1_5, arg2_5) {
        if (arg1_5) {
          res_2.status(500).send({
            error: arg1_5
          });
          return;
        }
        arg2_5.GetStations({
          lineupId: req_2.params.lineupid
        }, function (arg1_6, arg2_6) {
          if (arg1_6) {
            res_2.status(500).send({
              error: "Error getting stations (V2): " + arg1_6.message,
              details: arg1_6.stack
            });
            return;
          }
          if (arg2_6.GetStationsResult.ErrorCode == 0) {
            res_2.send(rh.getDerefValue("GetStationsResult.Stations.StationV2", arg2_6, true));
          } else {
            res_2.status(400).send({
              error: arg2_6.GetStationsResult.ErrorDescription
            });
          }
        });
      });
    } else {
      mediaWS.createClientV1(function (arg1_7, arg2_7) {
        if (arg1_7) {
          res_2.status(500).send({
            error: arg1_7
          });
          return;
        }
        arg2_7.GetStations({
          LineupId: req_2.params.lineupid
        }, function (arg1_8, arg2_8) {
          if (arg1_8) {
            res_2.status(500).send({
              error: "Error getting stations (V1): " + arg1_8.message,
              details: arg1_8.stack
            });
            return;
          }
          if (arg2_8.GetStationsResult.ErrorCode == 0) {
            var derefValue = rh.getDerefValue("GetStationsResult.Stations.Station", arg2_8, true);
            var derefValue_2 = rh.getDerefValue("GetStationsResult.Images.StationImage", arg2_8, true);
            _.each(derefValue, function (arg1_9) {
              if (arg1_9.ImageID != "0") {
                var value_7 = _.find(derefValue_2, {
                  ImageID: arg1_9.ImageID
                });
                if (value_7) {
                  arg1_9.Image = value_7.Image;
                }
              }
            });
            res_2.send(derefValue);
          } else {
            res_2.status(400).send({
              error: arg2_8.GetStationsResult.ErrorDescription
            });
          }
        });
      });
    }
  });
  var value = {
    BROADCAST_VIDEO: {
      type: "BROADCAST_VIDEO",
      xmlderef: "c4soap.broadcasts.broadcast",
      infoderef: "c4soap.broadcast"
    },
    BROADCAST_AUDIO: {
      type: "BROADCAST_AUDIO",
      xmlderef: "c4soap.broadcasts.broadcast",
      infoderef: "c4soap.broadcast"
    },
    MOVIE: {
      type: "MOVIE",
      xmlderef: "c4soap.movies.movie",
      infoderef: "c4soap.movie"
    },
    ALBUM: {
      type: "ALBUM",
      xmlderef: "c4soap.albums.album",
      infoderef: "c4soap.album"
    },
    PLAYLIST: {
      type: "PLAYLIST",
      xmlderef: "c4soap.playlists.playlist",
      infoderef: "c4soap.playlist"
    }
  };
  var keys_2 = Object.keys(value);
  exports.getMediaByType = function (arg1_10) {
    var value_8 = {};
    return Promise.map(arg1_10, function (arg1_11) {
      if (keys_2.indexOf(arg1_11.toUpperCase()) != -1) {
        var value_9 = value[arg1_11.toUpperCase()];
        return director.sendCommandPromise("GetMediaByType", {
          type: value_9.type
        }, false).then(function (arg1_12) {
          var value_10 = rh.parser.toJson(arg1_12, {
            sanitize: false,
            object: true,
            coerce: true
          });
          value_10 = rh.getDerefValue(value_9.xmlderef, value_10, true);
          value_8[arg1_11.toUpperCase()] = value_10;
        });
      } else {
        return Promise.reject(new Error("Unknown types parameter: " + arg1_11 + "; Possible values: " + keys_2.join(",")));
      }
    }).then(function () {
      return value_8;
    });
  };
  exports.getMediaByDeviceAndType = function (arg1_13, arg2_9) {
    var value_11 = {};
    return Promise.map(arg2_9, function (arg1_14) {
      if (keys_2.indexOf(arg1_14.toUpperCase()) != -1) {
        var value_12 = value[arg1_14.toUpperCase()];
        return director.sendCommandPromise("GetMediaByDevice", {
          iddevice: arg1_13,
          type: value_12.type
        }, false).then(function (arg1_15) {
          var value_13 = rh.parser.toJson(arg1_15, {
            sanitize: false,
            object: true,
            coerce: true
          });
          value_13 = rh.getDerefValue(value_12.xmlderef, value_13, true);
          value_11[arg1_14.toUpperCase()] = value_13;
        });
      } else {
        return Promise.reject(new Error("Unknown types parameter: " + arg1_14 + "; Possible values: " + keys_2.join(",")));
      }
    }).then(function () {
      return value_11;
    });
  };
  exports.removeMediaByDeviceAndType = function (arg1_16, arg2_10) {
    var value_14 = {};
    return Promise.map(arg2_10, function (arg1_17) {
      if (keys_2.indexOf(arg1_17.toUpperCase()) != -1) {
        var value_15 = value[arg1_17.toUpperCase()];
        return director.sendCommandPromise("RemoveMediaByDevice", {
          iddevice: arg1_16,
          type: value_15.type
        }, false).then(function (arg1_18) {
          var value_16 = rh.parser.toJson(arg1_18, {
            sanitize: false,
            object: true,
            coerce: true
          });
          value_14[arg1_17.toUpperCase()] = value_16.c4soap.$t;
        });
      } else {
        return Promise.reject(new Error("Unknown types parameter: " + arg1_17 + "; Possible values: " + keys_2.join(",")));
      }
    }).then(function () {
      return value_14;
    });
  };
  function helper(arg1_19) {
    if (arg1_19.info && arg1_19.info.cover_art_url) {
      return requestPromise({
        url: arg1_19.info.cover_art_url,
        encoding: "base64"
      }).then(function (arg1_20) {
        arg1_19.info.cover_art = arg1_20.body;
        delete arg1_19.info.cover_art_url;
        return Promise.resolve();
      });
    } else {
      return Promise.resolve();
    }
  }
  exports.addOrEditMedia = function (arg1_21) {
    var value_17 = "AddMediaInfo";
    if (arg1_21.idmedia) value_17 = "ModifyMediaInfo";
    var value_18 = _.clone(arg1_21);
    return helper(value_18).then(function () {
      value_18.info = rh.toObjAsElements(arg1_21.info, "info");
      value_18.type = arg1_21.type.toUpperCase();
      return director.sendCommandPromise(value_17, value_18, false);
    }).then(function (arg1_22) {
      var value_19 = rh.parser.toJson(arg1_22, {
        sanitize: false,
        object: true,
        coerce: true
      });
      if (value_19.c4soap.$t) {
        return {
          id: parseInt(value_19.c4soap.$t)
        };
      } else {
        return {
          id: arg1_21.idmedia
        };
      }
    });
  };
  router.get("/media_by_type", rh.requireAuth("/director-readonly"), function (req_3, res_3) {
    exports.getMediaByType(rh.getOptionalQueryParam(req_3.query.TYPES, "").split(/,/)).then(function (arg1_23) {
      if (rh.getOptionalParam(req_3.query, "SUMMARY", "boolean")) {
        var value_20 = {};
        _.each(arg1_23, function (arg1_24, arg2_11) {
          if (Array.isArray(arg1_24)) value_20[arg2_11] = arg1_24.length;
        });
        res_3.send(value_20);
      } else {
        res_3.send(arg1_23);
      }
    }).catch(function (error_2) {
      res_3.status(400).send({
        error: error_2.message
      });
    });
  });
  router.get("/media/:iddevice", rh.requireAuth("/director-readonly"), function (req_4, res_4) {
    exports.getMediaByDeviceAndType(req_4.params.iddevice, rh.getOptionalQueryParam(req_4.query.TYPES, "").split(/,/)).then(function (arg1_25) {
      if (rh.getOptionalParam(req_4.query, "SUMMARY", "boolean")) {
        var value_21 = {};
        _.each(arg1_25, function (arg1_26, arg2_12) {
          if (Array.isArray(arg1_26)) value_21[arg2_12] = arg1_26.length;
        });
        res_4.send(value_21);
      } else {
        res_4.send(arg1_25);
      }
    }).catch(function (error_3) {
      res_4.status(400).send({
        error: error_3.message
      });
    });
  });
  router.delete("/media/:iddevice", rh.requireAuth("/director-readonly"), function (req_5, res_5) {
    exports.removeMediaByDeviceAndType(req_5.params.iddevice, rh.getOptionalQueryParam(req_5.query.TYPES, "").split(/,/)).then(function (arg1_27) {
      res_5.send(arg1_27);
    }).catch(function (error_4) {
      res_5.status(400).send({
        error: error_4.message
      });
    });
  });
  router.post("/media", rh.requireAuth("/director-readonly"), function (req_6, res_6) {
    var body_2 = req_6.body;
    exports.addOrEditMedia(body_2).then(function (arg1_28) {
      res_6.send(arg1_28);
    }).catch(function (error_5) {
      res_6.status(400).send({
        error: error_5.message
      });
    });
  });
  router.get("/media/:type/:idmedia", rh.requireAuth("/director-readonly"), function (req_7, res_7) {
    var value_22 = req_7.params.type.toUpperCase();
    var value_23 = value[value_22];
    director.sendCommandPromise("GetMediaInfo", {
      idmedia: req_7.params.idmedia,
      type: value_22
    }, false).then(function (arg1_29) {
      var value_24 = rh.parser.toJson(arg1_29, {
        sanitize: false,
        object: true,
        coerce: true
      });
      value_24 = rh.getDerefValue(value_23.infoderef, value_24, false);
      if (value_24) {
        res_7.send(value_24);
      } else {
        res_7.status(404).send({
          error: "No media found with that ID"
        });
      }
    }).catch(function (error_6) {
      res_7.status(400).send({
        error: error_6.message
      });
    });
  });
  router.delete("/media/:iddevice/:type/:idmedia", rh.requireAuth("/director-readonly"), function (req_8, res_8) {
    director.sendCommandPromise("RemoveMediaData", {
      iddevice: req_8.params.iddevice,
      idmedia: req_8.params.idmedia,
      type: req_8.params.type.toUpperCase()
    }, false).then(function (arg1_30) {
      var value_25 = rh.parser.toJson(arg1_30, {
        sanitize: false,
        object: true,
        coerce: true
      });
      res_8.send({
        result: value_25.c4soap.$t
      });
    }).catch(function (error_7) {
      res_8.status(400).send({
        error: error_7.message
      });
    });
  });
  router.get("/servers", function (req_9, res_9) {
    smbclient.getSmbServers().then(function (arg1_31) {
      res_9.send(arg1_31);
    });
  });
  router.get("/servers/:host", rh.requireAuth("/director-readonly"), function (req_10, res_10) {
    var value_26 = "guest";
    if (req_10.query.USER) value_26 = req_10.query.USER;
    var value_27;
    if (req_10.query.PASSWORD) value_27 = req_10.query.PASSWORD;
    var value_28 = "";
    if (req_10.query.WORKGROUP) value_28 = req_10.query.WORKGROUP;
    smbclient.getSmbShareList(req_10.params.host, value_26, value_27, value_28).catch(function (error_8) {
      console.log("Error looking at entry ", entry.name);
    }).then(function (arg1_32) {
      res_10.send(arg1_32);
    });
  });
  var value_2 = {};
  function helper_2(req_11, res_11, arg3) {
    var value_29 = "guest";
    if (req_11.query.USER) value_29 = req_11.query.USER;
    var value_30;
    if (req_11.query.PASSWORD) value_30 = req_11.query.PASSWORD;
    var value_31 = "";
    if (req_11.query.WORKGROUP) value_31 = req_11.query.WORKGROUP;
    var value_32 = req_11.params.host + req_11.params.share;
    let value_34 = arg3.split("/");
    _.each(value_34, function (arg1_33, arg2_13) {
      if (arg1_33.indexOf(" ") != -1) {
        value_34[arg2_13] = "\"" + arg1_33 + "\"";
      }
    });
    arg3 = value_34.join("");
    var value_33 = "'\\\\" + req_11.params.host + "\\" + req_11.params.share + "' -c 'cd " + arg3 + ";dir'";
    smbclient.executeSmbclientCmd(value_33, value_29, value_30, value_31, undefined).then(function (arg1_34, arg2_14) {
      var value_35 = arg1_34 + arg2_14;
      var value_36 = value_35.split(/\n/im);
      var items = [];
      for (var value_37 = 0; value_37 < value_36.length; value_37++) {
        entry = value_36[value_37].match(/\s{2}(.*?)\s+([ADHSR]*)\s+(\d+)\s+(\w{3}\s\w{3}\s{1,2}\d{1,2}\s\d{2}:\d{2}:\d{2}\s\d{4})$/);
        if (entry && Array.isArray(entry)) {
          items.push({
            name: entry[1],
            type: entry[2],
            size: entry[3],
            timestamp: entry[4]
          });
        }
      }
      res_11.send(items);
    });
  }
  router.get("/servers/:host/:share", rh.requireAuth("/director-readonly"), function (req_12, res_12) {
    helper_2(req_12, res_12, "/");
  });
  router.get("/servers/:host/:share/*", rh.requireAuth("/director-readonly"), function (req_13, res_13) {
    console.log("listing for", req_13.params[0]);
    helper_2(req_13, res_13, req_13.params[0]);
  });
  return router;
}
