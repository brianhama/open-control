// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var util = require("util");
var router = require("express").Router();
var _ = require("lodash");
var rh = require("./routeHelper.js");
var sift = require("sift");
var Promise = require("bluebird");
var loki = require("lokijs");
var async = require("async");
var db = new loki("bindingManager");
var director = null;
var logger = null;
var config = null;
var itemsRoutes = null;
exports.init = function () {
  director = require("./director");
  logger = require("./logger");
  config = require("./config");
  itemsRoutes = require("./itemsRoutes");
  director.on("OnBindingRemoved", function (arg1) {
    processBinding(arg1);
  });
  director.on("OnBindingAdded", function (arg1_2) {
    processBinding(arg1_2);
  });
  setupRoutes();
  return router;
};
var avbindings;
exports.avbindings = avbindings = db.addCollection("avBindings", {
  indices: ["id", "bindingId", "bindingClass", "hidden"]
});
var Connections_AddBinding;
exports.Connections_AddBinding = Connections_AddBinding = function (arg1_3, arg2, arg3, arg4, arg5, arg6) {
  director.sendCommand("AddBinding", {
    idproviderdevice: arg1_3,
    idproviderbinding: arg2,
    idconsumerdevice: arg3,
    idconsumerbinding: arg4,
    class: arg5
  }, true, function (arg1_4, arg2_2) {
    if (arg6) arg6(arg1_4, arg2_2);
  });
};
var Connections_RemoveBinding;
exports.Connections_RemoveBinding = Connections_RemoveBinding = function (arg1_5, arg2_3, arg3_2, arg4_2) {
  Connections_GetBindingsByDevice(arg1_5, function (arg1_6, arg2_4) {
    if (arg1_6) {
      arg4_2(arg1_6);
      return;
    }
    var value = false;
    var value_2 = false;
    async.each(arg2_4, function (arg1_7, arg2_5) {
      if (arg1_7.bindingId == arg2_3) {
        if (arg3_2 == arg1_7.bindingClass) value = true;
        if (arg3_2 == "ALL" || value == true) {
          value_2 = true;
          if (arg1_7.inputoutput == "Output") {
            arg4_2({
              error: "Must be called on a consumer."
            });
            arg2_5();
            return;
          }
          director.sendCommand("RemoveBinding", {
            idconsumerdevice: arg1_5,
            idconsumerbinding: arg2_3,
            class: arg3_2
          }, false, function (arg1_8, arg2_6) {
            arg2_5();
          });
        } else {
          arg2_5();
        }
      } else {
        arg2_5();
      }
    }, function (arg1_9, arg2_7) {
      if (arg4_2) {
        if (value_2) arg4_2(null, {
          status: "sent"
        }); else arg4_2({
          error: "No binding found to remove."
        });
      }
    });
  });
};
var Connections_GetBindingsByClass;
exports.Connections_GetBindingsByClass = Connections_GetBindingsByClass = function (arg1_10, arg2_8, arg3_3) {
  var value_3;
  if (arg2_8.toLowerCase() == "output") value_3 = "True"; else if (arg2_8.toLowerCase() == "input") value_3 = "False"; else {
    arg3_3({
      error: "Invalid inputoutput. Must be Input or Output."
    });
    return;
  }
  let value_4 = avbindings.chain().find({
    bindingClass: arg1_10,
    inputoutput: arg2_8
  }).simplesort("id").data({
    removeMeta: true
  });
  arg3_3(null, value_4);
};
var Connections_GetBindings;
exports.Connections_GetBindings = Connections_GetBindings = function (arg1_11, arg2_9) {
  if (arg2_9 && (arg2_9.id || arg2_9.name || arg2_9.type || arg2_9.typeName)) {
    var value_5 = {};
    if (arg2_9.id) value_5.id = arg2_9.id;
    if (arg2_9.name) value_5.name = arg2_9.name;
    if (arg2_9.type) value_5.type = arg2_9.type;
    if (arg2_9.typeName) value_5.typeName = arg2_9.typeName;
    delete arg2_9.name;
    delete arg2_9.type;
    delete arg2_9.typeName;
    var value_6 = sift(value_5, director.ItemTable);
    value_6 = _.map(value_6, "id");
    Promise.map(value_6, function (arg1_12) {
      return exports.Connections_GetBindingsByDevice_Promise(arg1_12);
    }).then(_.flatten).then(function (arg1_13) {
      arg1_11(null, arg1_13);
    }).catch(function (error_2) {
      arg1_11(error_2);
    });
  } else {
    director.sendCommand("GetBindings", {}, false, function (arg1_14, arg2_10) {
      if (arg2_10) Connections_ParseDeviceBindings(arg2_10, arg1_11); else arg1_11(arg1_14);
    });
  }
};
function getNameForDeviceID(arg1_15) {
  var value_7 = director.ItemTableIndexedByDevice[arg1_15];
  if (value_7) {
    if (value_7.type == 6) {
      var value_8 = director.ItemTableIndexedByDevice[value_7.firstProxy];
      if (value_8) return value_8.name;
    } else {
      return value_7.name;
    }
  } else return "";
}
var Connections_GetAllBindingsByProxy;
exports.Connections_GetAllBindingsByProxy = Connections_GetAllBindingsByProxy = function (arg1_16, arg2_11) {
  var value_9 = director.ItemTableIndexedByDevice[arg1_16];
  var items = [];
  async.parallel([function (arg1_17) {
    Connections_GetBindingsByDevice(arg1_16, function (arg1_18, arg2_12) {
      if (arg1_18) {
        arg1_17(arg1_18);
        return;
      }
      var length_2 = arg2_12.length;
      for (var value_10 = 0; value_10 < length_2; value_10++) {
        items.push(arg2_12[value_10]);
      }
      arg1_17();
    });
  }, function (arg1_19) {
    if (value_9 && value_9.protocolId && arg1_16 != value_9.protocolId) {
      Connections_GetBindingsByDevice(value_9.protocolId, function (arg1_20, arg2_13) {
        if (arg1_20) {
          arg1_19(arg1_20);
          return;
        }
        var length_3 = arg2_13.length;
        for (var value_11 = 0; value_11 < length_3; value_11++) {
          items.push(arg2_13[value_11]);
        }
        arg1_19();
      });
    } else {
      arg1_19();
    }
  }], function (arg1_21, arg2_14) {
    if (arg2_11) {
      if (arg1_21) arg2_11(arg1_21); else arg2_11(null, items);
    }
  });
};
var Connections_ParseDeviceBindings;
exports.Connections_ParseDeviceBindings = Connections_ParseDeviceBindings = function (arg1_22, arg2_15) {
  var value_12;
  var value_13 = null;
  try {
    value_12 = rh.parser.toJson(arg1_22, {
      sanitize: false,
      object: true
    }).c4soap;
  } catch (error_3) {
    logger.error("error parsing device bindings:", arg1_22);
    arg2_15({
      error: error_3.message
    });
    return;
  }
  if (typeof value_12.bindings !== "undefined") {
    var binding_2 = value_12.bindings.binding;
    if (binding_2 && !binding_2.length) binding_2 = [binding_2];
    if (!binding_2) binding_2 = [];
    _.each(binding_2, function (arg1_23) {
      switch (arg1_23.type) {
        case 1:
          arg1_23.typeName = "Control";
          break;
        case 2:
          arg1_23.typeName = "Proxy";
          break;
        case 3:
          arg1_23.typeName = "Audio/Video";
          break;
        case 4:
          arg1_23.typeName = "Network";
          break;
        case 5:
          arg1_23.typeName = "Video";
          break;
        case 6:
          arg1_23.typeName = "Audio";
          break;
        case 7:
          arg1_23.typeName = "RoomControl";
          break;
      }
      if (arg1_23.provider == "1") arg1_23.inputoutput = "Output"; else if (arg1_23.provider == "0") arg1_23.inputoutput = "Input";
      arg1_23.id = arg1_23.deviceid;
      arg1_23.bindingName = arg1_23.name;
      arg1_23.bindingType = arg1_23.typeName;
      arg1_23.bindingId = arg1_23.bindingid;
    });
    var items_2 = [];
    _.each(binding_2, function (arg1_24) {
      arg1_24.provider = undefined;
      delete arg1_24.provider;
      director.addBindingTypeToItem(arg1_24);
      var items_3 = [];
      if (arg1_24.bindingclasses) {
        items_3 = arg1_24.bindingclasses.bindingclass;
        if (!(items_3 instanceof Array)) items_3 = [items_3];
      }
      var value_14 = {};
      if (arg1_24.boundprovider) {
        value_14 = arg1_24.boundprovider.bound;
      }
      var items_4 = [];
      if (arg1_24.boundconsumers) {
        items_4 = arg1_24.boundconsumers.bound;
        if (!(items_4 instanceof Array)) items_4 = [items_4];
      }
      if (arg1_24.isbound == 0) {
        _.each(items_3, function (arg1_25) {
          if (arg1_25) {
            items_2.push({
              id: arg1_24.deviceid,
              name: getNameForDeviceID(arg1_24.deviceid),
              bindingId: arg1_24.bindingid,
              bindingName: arg1_24.name,
              bindingType: arg1_24.typeName,
              bindingClass: arg1_25.class,
              inputoutput: arg1_24.inputoutput,
              connections: [],
              hidden: arg1_24.flags
            });
          } else {
            logger.warn("binding with empty binding class in device " + arg1_24.deviceid + " and binding " + arg1_24.bindingid);
          }
        });
      } else if (arg1_24.isbound == "1" && arg1_24.inputoutput == "Output") {
        _.each(items_3, function (arg1_26) {
          var items_5 = [];
          _.each(items_4, function (arg1_27) {
            if (!Array.isArray(arg1_27.boundclasses.boundclass)) arg1_27.boundclasses.boundclass = [arg1_27.boundclasses.boundclass];
            var boundclass_2 = arg1_27.boundclasses.boundclass;
            _.each(boundclass_2, function (arg1_28) {
              if (arg1_26.class == arg1_28) {
                var value_15 = director.ItemTableIndexedByDevice[arg1_27.deviceid];
                if (!value_15) {} else {
                  items_5.push({
                    id: arg1_27.deviceid,
                    name: getNameForDeviceID(arg1_27.deviceid),
                    roomId: value_15.roomId,
                    roomName: value_15.roomName,
                    bindingId: arg1_27.bindingid,
                    bindingName: arg1_27.name,
                    bindingClass: arg1_26.class
                  });
                }
              }
            });
          });
          items_2.push({
            id: arg1_24.deviceid,
            name: getNameForDeviceID(arg1_24.deviceid),
            bindingId: arg1_24.bindingid,
            bindingName: arg1_24.name,
            bindingType: arg1_24.typeName,
            bindingClass: arg1_26.class,
            inputoutput: arg1_24.inputoutput,
            connections: items_5,
            hidden: arg1_24.flags
          });
        });
      } else if (arg1_24.isbound == "1" && arg1_24.inputoutput == "Input") {
        _.each(items_3, function (arg1_29) {
          var items_6 = [];
          var boundclass_3 = value_14.boundclasses.boundclass;
          if (!Array.isArray(boundclass_3)) boundclass_3 = [boundclass_3];
          _.each(boundclass_3, function (arg1_30) {
            if (arg1_29.class == arg1_30) {
              var value_16 = director.ItemTableIndexedByDevice[value_14.deviceid];
              if (!value_16) {} else {
                items_6.push({
                  id: value_14.deviceid,
                  name: getNameForDeviceID(value_14.deviceid),
                  roomId: value_16.roomId,
                  roomName: value_16.roomName,
                  bindingId: value_14.bindingid,
                  bindingName: value_14.name
                });
              }
            }
          });
          items_2.push({
            id: arg1_24.deviceid,
            name: getNameForDeviceID(arg1_24.deviceid),
            bindingId: arg1_24.bindingid,
            bindingName: arg1_24.name,
            bindingType: arg1_24.typeName,
            bindingClass: arg1_29.class,
            inputoutput: arg1_24.inputoutput,
            connections: items_6,
            hidden: arg1_24.flags
          });
        });
      }
    });
    if (arg2_15 && value_13) arg2_15(value_13, null); else if (arg2_15) arg2_15(null, items_2);
  }
};
var Connections_GetBindingsByDevice;
exports.Connections_GetBindingsByDevice = Connections_GetBindingsByDevice = function (arg1_31, arg2_16) {
  director.sendCommand("GetBindingsByDevice", {
    iddevice: arg1_31
  }, false, function (arg1_32, arg2_17) {
    if (arg2_17) Connections_ParseDeviceBindings(arg2_17, arg2_16); else arg2_16(arg1_32);
  });
};
exports.Connections_GetBindingsByDevice_Promise = Promise.promisify(Connections_GetBindingsByDevice);
var cacheItemBindingsThrottled = _.debounceReduce(function (arg1_33) {
  var value_17 = _.uniq(arg1_33);
  logger.info("cacheItemBindingsThrottled:" + JSON.stringify(value_17));
  for (let value_18 of value_17) {
    cacheItemBindings(value_18);
  }
}, 250, function (arg1_34, arg2_18) {
  return (arg1_34 || []).concat(arg2_18);
});
function addOrUpdateBinding(arg1_35) {
  let value_19 = avbindings.find({
    id: arg1_35.id,
    bindingId: arg1_35.bindingId,
    bindingClass: arg1_35.bindingClass
  });
  if (value_19.length) {
    for (let value_20 of value_19) {
      if (rh.mergeChanged(value_20, arg1_35)) avbindings.update(value_20);
    }
  } else {
    avbindings.insert(arg1_35);
  }
}
function waitForItem(arg1_36) {
  return new Promise(function (resolve_2, reject) {
    var value_21 = rh.onWithTimeout(director, "bOnItemAdded", function (arg1_37) {
      if (arg1_37.iditem == arg1_36) {
        value_21({
          clear: true,
          removeListener: true
        });
        resolve_2();
      }
    }, function (arg1_38) {
      value_21({
        clear: true,
        removeListener: true
      });
      reject();
    }, 20000);
  });
}
function waitForBinding(arg1_39, arg2_19) {
  return new Promise(function (resolve_3, reject_2) {
    var value_22 = rh.onWithTimeout(avbindings, "insert", function (arg1_40) {
      if (!Array.isArray(arg1_40)) arg1_40 = [arg1_40];
      for (let value_23 of arg1_40) {
        if (value_23.id == arg1_39 && value_23.bindingId == arg2_19) {
          value_22({
            clear: true,
            removeListener: true
          });
        }
      }
    }, function (arg1_41) {
      value_22({
        clear: true,
        removeListener: true
      });
      reject_2();
    }, 20000);
  });
}
var cacheItemBindings;
exports.cacheItemBindings = cacheItemBindings = function (arg1_42) {
  return new Promise(function (resolve_4, reject_3) {
    exports.Connections_GetBindingsByDevice(arg1_42, function (arg1_43, arg2_20) {
      if (arg1_43) {
        reject_3();
        return;
      }
      logger.verbose("got initial bindings by device for ", arg1_42);
      if (!arg1_43) exports.fillInIcons(arg2_20);
      for (let value_24 of arg2_20) {
        addOrUpdateBinding(value_24);
      }
      resolve_4();
    });
  });
};
var fillInIcons;
exports.fillInIcons = fillInIcons = function (arg1_44) {
  _.each(arg1_44, function (arg1_45) {
    if (arg1_45.bindingType == "Proxy") {
      var value_25 = director.ItemTableIndexedByDevice[arg1_45.id];
      if (!value_25) {
        logger.warn("Missing item from items table that is present in binding state ", arg1_45.id);
        return;
      }
      if (value_25.type == 7) {
        var value_26 = false;
        _.each(arg1_45.connections, function (arg1_46) {
          var value_28 = director.ItemTableIndexedByDevice[arg1_46.id];
          var items_7 = [_.find(value_28.proxyMeta, {
            proxybindingid: arg1_45.bindingId
          })];
          if (typeof items_7[0] == "undefined") {} else if (items_7[0].smallImage == "devices_sm\\c4.gif") {
            value_26 = true;
          } else {
            value_26 = true;
            value_25.proxyMeta = items_7;
          }
        });
        if (!value_26) {
          if (value_25.proxyMeta.length == 1) {
            var value_27 = sift({
              protocolId: value_25.id
            }, director.ItemTable);
            if (value_27[0]) {
              value_27[0].proxyMeta = value_25.proxyMeta;
            }
          }
        }
      }
    }
  });
};
exports.initializeBindings = function () {
  return new Promise(function (resolve_5, reject_4) {
    exports.Connections_GetBindings(function (arg1_47, arg2_21) {
      if (arg1_47) {
        logger.info("Error getting bindings: ", arg1_47.message);
        reject_4(arg1_47);
        return;
      }
      checkForHiddenControlBindings(arg2_21);
      fillInIcons(arg2_21);
      avbindings.clear();
      avbindings.insert(JSON.parse(JSON.stringify(arg2_21)));
      resolve_5();
    });
  });
};
function checkForHiddenControlBindings(arg1_48) {
  var value_29 = {};
  _.each(arg1_48, function (arg1_49) {
    var value_30 = value_29[arg1_49.id];
    if (!value_30) {
      value_29[arg1_49.id] = {
        bindings: [],
        allControlBindingsHidden: true
      };
      value_30 = value_29[arg1_49.id];
    }
    value_30.bindings.push(arg1_49);
    value_30.allControlBindingsHidden &= arg1_49.hidden == 1;
  });
  _.each(Object.keys(value_29), function (arg1_50) {
    var value_31 = value_29[arg1_50];
    var value_32 = director.ItemTableIndexedByDevice[arg1_50];
    if (value_32) {
      if (value_32.allControlBindingsHidden != value_31.allControlBindingsHidden) {
        value_32.allControlBindingsHidden = value_31.allControlBindingsHidden;
        director.Items.update(value_32);
      }
    }
  });
}
var processBinding;
exports.processBinding = processBinding = function (arg1_51) {
  logger.info("Processing Binding: " + JSON.stringify(arg1_51));
  if (arg1_51.evtName == "OnItemRemoved") {
    avbindings.removeWhere({
      id: arg1_51.iditem
    });
    return;
  }
  if (arg1_51.evtName == "OnItemNameChanged") {
    var value_33 = director.ItemTableIndexedByDevice[arg1_51.iditem];
    var protocolId_2 = value_33.protocolId;
    var iditem_2 = arg1_51.iditem;
    for (let value_37 of avbindings.data) {
      let value_38 = false;
      if (value_33.proxyOrder == 1 && value_37.id == protocolId_2) {
        value_37.name = arg1_51.name;
        value_38 = true;
      }
      if (value_37.id == iditem_2) {
        value_37.name = arg1_51.name;
        value_38 = true;
      }
      for (let value_39 of value_37.connections) {
        if (value_39.roomId == iditem_2) {
          value_39.roomName = arg1_51.name;
          value_38 = true;
        }
        if (value_39.id == iditem_2) {
          value_39.name = arg1_51.name;
          value_38 = true;
        }
        if (value_33.proxyOrder == 1 && value_39.id == protocolId_2) {
          value_39.name = arg1_51.name;
          value_38 = true;
        }
      }
      if (value_38) avbindings.update(value_37);
    }
  }
  if (arg1_51.evtName == "OnItemMoved") {
    var value_34 = director.ItemTableIndexedByDevice[arg1_51.iditem];
    var value_35 = director.Items.projectItems.find({
      protocolId: value_34.protocolId
    });
    return Promise.map(value_35, function (arg1_52) {
      return cacheItemBindings(arg1_52.id);
    });
  }
  var value_36 = Promise.resolve();
  if (arg1_51.iddevice && !director.ItemTableIndexedByDevice[arg1_51.iddevice]) {
    value_36 = waitForItem(arg1_51.iddevice);
  }
  value_36.then(function () {
    if (arg1_51.evtName == "OnBindingEntryAdded") {
      cacheItemBindingsThrottled(arg1_51.iddevice);
      return;
    }
    if (arg1_51.evtName == "OnBindingEntryRenamed") {
      let value_40 = avbindings.find({
        id: arg1_51.iddevice,
        bindingId: arg1_51.idbinding
      });
      for (let value_41 of value_40) {
        if (value_41.bindingName != arg1_51.name) {
          value_41.bindingName = arg1_51.name;
          avbindings.update(value_41);
        }
      }
      value_40 = avbindings.find({
        "connections.id": arg1_51.iddevice
      });
      for (let value_42 of value_40) {
        for (let value_43 of value_42.connections) {
          if (value_43.bindingId == arg1_51.idbinding) {
            if (value_43.bindingName != arg1_51.name) {
              value_43.bindingName = arg1_51.name;
              avbindings.update(value_42);
            }
          }
        }
      }
      return;
    }
  });
  if (arg1_51.evtName == "OnBindingRemoved") {
    let value_44 = avbindings.find({
      id: arg1_51.iddeviceprovider,
      bindingId: arg1_51.idbindingprovider,
      bindingClass: arg1_51.classname
    })[0];
    if (value_44) {
      for (let value_46 = value_44.connections.length - 1; value_46 >= 0; value_46--) {
        let value_47 = value_44.connections[value_46];
        if (value_47.id == arg1_51.iddeviceconsumer && value_47.bindingId == arg1_51.idbindingconsumer) {
          value_44.connections.splice(value_46, 1);
          avbindings.update(value_44);
          break;
        }
      }
    }
    let value_45 = avbindings.find({
      id: arg1_51.iddeviceconsumer,
      bindingId: arg1_51.idbindingconsumer,
      bindingClass: arg1_51.classname
    })[0];
    if (value_45) {
      for (let value_48 = value_45.connections.length - 1; value_48 >= 0; value_48--) {
        let value_49 = value_45.connections[value_48];
        if (value_49.id == arg1_51.iddeviceprovider && value_49.bindingId == arg1_51.idbindingprovider) {
          value_45.connections.splice(value_48, 1);
          avbindings.update(value_45);
          break;
        }
      }
    }
    return;
  }
  if (arg1_51.evtName == "OnBindingEntryRemoved") {
    avbindings.removeWhere({
      id: arg1_51.iddevice,
      bindingId: arg1_51.idbinding
    });
    return;
  }
  if (arg1_51.evtName == "OnBindingAdded") {
    let callback = function () {
      let value_51 = false;
      let value_52 = avbindings.find({
        id: arg1_51.iddeviceconsumer,
        bindingId: arg1_51.idbindingconsumer,
        bindingClass: arg1_51.classname
      })[0];
      if (value_52) {
        let value_54 = director.ItemTableIndexedByDevice[arg1_51.iddeviceprovider];
        if (!value_54) return false;
        value_51 = true;
        if (!Array.isArray(value_52.connections)) value_52.connections = [];
        let value_55 = avbindings.find({
          id: arg1_51.iddeviceprovider,
          bindingId: arg1_51.idbindingprovider
        })[0];
        let value_56 = Promise.resolve();
        if (!value_55) {
          value_56 = waitForBinding(arg1_51.iddeviceprovider, arg1_51.idbindingprovider).then(function () {
            value_55 = avbindings.find({
              id: arg1_51.iddeviceprovider,
              bindingId: arg1_51.idbindingprovider
            })[0];
          });
        }
        value_56.then(function () {
          let value_57 = sift({
            id: arg1_51.iddeviceprovider,
            bindingId: arg1_51.idbindingprovider
          }, value_52.connections)[0];
          if (!value_57) {
            value_52.connections.push({
              id: arg1_51.iddeviceprovider,
              name: value_54.name,
              roomId: value_54.roomId,
              roomName: value_54.roomName,
              bindingId: arg1_51.idbindingprovider,
              bindingName: value_55.bindingName
            });
            avbindings.update(value_52);
          }
        });
      }
      let value_53 = avbindings.find({
        id: arg1_51.iddeviceprovider,
        bindingId: arg1_51.idbindingprovider,
        bindingClass: arg1_51.classname
      })[0];
      if (value_53) {
        let value_58 = director.ItemTableIndexedByDevice[arg1_51.iddeviceconsumer];
        if (!value_58) return false;
        value_51 = true;
        if (!Array.isArray(value_53.connections)) value_53.connections = [];
        let value_59 = avbindings.find({
          id: arg1_51.iddeviceconsumer,
          bindingId: arg1_51.idbindingconsumer
        })[0];
        let value_60 = Promise.resolve();
        if (!value_59) {
          value_60 = waitForBinding(arg1_51.iddeviceconsumer, arg1_51.idbindingconsumer).then(function () {
            value_59 = avbindings.find({
              id: arg1_51.iddeviceconsumer,
              bindingId: arg1_51.idbindingconsumer
            })[0];
          });
        }
        value_60.then(function () {
          let value_61 = sift({
            id: arg1_51.iddeviceconsumer,
            bindingId: arg1_51.idbindingconsumer
          }, value_53.connections)[0];
          if (!value_61) {
            value_53.connections.push({
              id: arg1_51.iddeviceconsumer,
              name: value_58.name,
              roomId: value_58.roomId,
              roomName: value_58.roomName,
              bindingId: arg1_51.idbindingconsumer,
              bindingName: value_59.bindingName,
              bindingClass: value_59.bindingClass
            });
            avbindings.update(value_53);
          }
        });
      }
      return value_51;
    };
    let value_50 = callback();
    if (!value_50) {
      waitForItem(arg1_51.iddeviceprovider).then(function () {
        return waitForItem(arg1_51.iddeviceconsumer);
      }).then(function () {
        callback();
      }).catch(function (error_4) {
        logger.error("Exception while adding binding...", error_4);
      });
    }
  }
  if (arg1_51.evtName == "OnNetworkBindingRemoved") {
    logger.info("OnNetworkBindingAdded caching bindings for " + arg1_51.iddevice);
    cacheItemBindingsQueue.enqueue(arg1_51.iddevice);
    return;
  }
};
router.get("/api/v1/lokiBindings", rh.parseQ, function (req_2, res_2) {
  var q_2 = req_2.locals.q;
  var value_62 = avbindings.chain().data({
    removeMeta: true
  });
  if (q_2) value_62 = rh.loadQ(q_2, value_62);
  exports.Connections_GetBindings(function (arg1_53, arg2_22) {
    var arg2_22_2 = arg2_22;
    if (q_2) arg2_22_2 = rh.loadQ(q_2, arg2_22);
    let value_63 = rh.compareObjects(arg2_22_2, value_62);
    console.log(value_63);
    if (arg1_53) res_2.status(400).send(arg1_53); else res_2.render("jsondiff", {
      open: "<*",
      close: "*>",
      left: arg2_22_2,
      right: value_62,
      hash: "obj.bindingClass + \":\" + obj.bindingId + \":\" + obj.id",
      detectMove: "true"
    });
  }, q_2);
});
var navCache = require("./navigatorCache.js");
var bindingPassThroughCache = navCache.passThroughCache({
  cacheName: "bindingPassThroughCache"
});
exports.itemAvBindingReq = function (arg1_54, arg2_23) {
  let value_64 = director.ItemTableIndexedByDevice[arg1_54.locals.deviceId];
  if (value_64.id == value_64.protocolId) {
    arg1_54.locals.q = rh.combineQand({
      id: value_64.id
    }, arg1_54.locals.q);
  } else {
    arg1_54.locals.q = rh.combineQand({
      id: {
        $in: [value_64.protocolId, value_64.id]
      }
    }, arg1_54.locals.q);
  }
  exports.avBindingReq(arg1_54, arg2_23);
};
exports.avBindingReq = function (req_3, res_3) {
  var SUBSCRIPTIONCLIENT_2 = req_3.query.SUBSCRIPTIONCLIENT;
  var value_65 = req_3.baseUrl + req_3.path + JSON.stringify(_.omit(req_3.query, ["SUBSCRIPTIONCLIENT", "JWT", "Q", "QUERY"])) + JSON.stringify(req_3.locals.q);
  if (!req_3.locals.q) req_3.locals.q = {
    id: {
      $ne: -1
    }
  };
  var value_66 = req_3.locals.fl || [];
  var value_67 = rh.stringToBoolean(req_3.query.DETAILEDCHANGES);
  if (SUBSCRIPTIONCLIENT_2) {
    var value_68;
    var items_8 = [];
    bindingPassThroughCache.start({
      cacheKey: value_65,
      req: req_3,
      res: res_3,
      setupRouteListeners: function (arg1_55) {
        var items_9 = [];
        var value_69;
        var value_70;
        var callback_2 = function () {
          callback_4();
          if (items_8.length != 0) {
            items_8 = [];
            arg1_55(items_8);
          }
        };
        if (value_67) {
          value_69 = _.throttle(function () {
            if (items_9.length > 0) {
              var items_9_2 = items_9;
              items_9 = [];
              arg1_55(items_9_2);
            }
          }, 1000, {
            leading: false,
            trailing: true
          });
          value_70 = function (arg1_56) {
            if (!Array.isArray(arg1_56.result)) arg1_56.result = [arg1_56.result];
            for (let value_71 of arg1_56.result) {
              let value_72 = _.omit(_.clone(value_71), ["$loki", "meta"]);
              if (value_66 && Array.isArray(value_66) && value_66.length > 0) value_72 = rh.filterItems(value_72, value_66);
              if (arg1_56.operation == "insert") {
                value_72.operation = arg1_56.operation;
                value_72.compareStatus = "changed";
              }
              if (arg1_56.operation == "update") {
                value_72.operation = arg1_56.operation;
                value_72.compareStatus = "changed";
              }
              if (arg1_56.operation == "delete") {
                value_72.operation = arg1_56.operation;
                value_72.compareStatus = "changed";
              }
              items_9.push(value_72);
            }
            value_69();
          };
        } else {
          value_69 = _.throttle(function () {
            if (items_9.length > 0) {
              var items_10 = value_68.data().map(arg1_57 => {
                return _.omit(arg1_57, ["$loki", "meta"]);
              });
              if (value_66 && Array.isArray(value_66) && value_66.length > 0) items_10 = rh.filterItems(items_10, value_66);
              let value_73 = rh.compareObjects(items_8, items_10);
              if (value_73.length > 0) {
                items_8 = JSON.parse(JSON.stringify(items_10));
                arg1_55(value_73);
              }
              items_9 = [];
            }
          }, 1000, {
            leading: false,
            trailing: true
          });
          value_70 = function (arg1_58) {
            items_9.push(arg1_58);
            value_69();
          };
        }
        let callback_4 = function () {
          avbindings.removeDynamicView(value_65);
          value_68 = avbindings.addDynamicView(value_65, {
            emitUpdates: true
          });
          value_68.applyFind(req_3.locals.q);
          value_68.on("insert", value_70);
          value_68.on("update", value_70);
          value_68.on("delete", value_70);
        };
        callback_4();
        avbindings.on("clear", callback_2);
        var callback_3 = function () {
          avbindings.removeDynamicView(value_65);
          value_68.removeListener("insert", value_70);
          value_68.removeListener("update", value_70);
          value_68.removeListener("delete", value_70);
          avbindings.removeListener("clear", callback_2);
        };
        return callback_3;
      },
      initCallback: function (arg1_59) {
        let items_11 = value_68.data().map(arg1_60 => {
          return _.omit(arg1_60, ["$loki", "meta"]);
        });
        if (value_66 && Array.isArray(value_66) && value_66.length > 0) items_11 = rh.filterItems(items_11, value_66);
        items_8 = items_8 = JSON.parse(JSON.stringify(items_11));
        arg1_59(items_11);
      }
    });
  } else {
    let items_12 = avbindings.find(req_3.locals.q).map(arg1_61 => {
      return _.omit(arg1_61, ["$loki", "meta"]);
    });
    if (value_66 && Array.isArray(value_66) && value_66.length > 0) items_12 = rh.filterItems(items_12, value_66);
    res_3.send(items_12);
  }
};
function setupRoutes() {
  router.get("/api/v1/loki/bindings", rh.requireAuth("/director-readonly"), rh.parseQ, exports.avBindingReq);
  router.get("/api/v1/loki/bindings/html", rh.requireAuth("/director-readonly"), rh.genericSubscription);
  router.get("/api/v1/loki/:id([0-9]+)/bindings", rh.requireAuth("/director-readonly"), director.checkDeviceId, rh.parseQ, exports.itemAvBindingReq);
  router.get("/api/v1/loki/:id([0-9]+)/bindings/html", rh.requireAuth("/director-readonly"), director.checkDeviceId, rh.genericSubscription);
}
