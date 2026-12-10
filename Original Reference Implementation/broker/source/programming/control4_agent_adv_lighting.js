var _ = require("lodash");
var Promise = require("bluebird");
var rh = require.main.require("./routeHelper.js");
var ph = require.main.require("./programmingHelper.js");
var sift = require('sift');

var director = null;
var initialized = false;

var dsdc = null;

exports.scenesCache = [];
exports.sceneCacheByID = null;
var advLightAgentId;

exports.init = function (pDirector) {
    if (initialized) return; //ignore init if already loaded and initialized.
    director = pDirector;
    if (!dsdc) dsdc = director.sendDeviceCommandPromise;

    var advLightListener = function (evt) {
        if (evt.data.adv_scene_delete || evt.data.adv_scene_added || evt.data.adv_scene_modified) {
            exports.sceneCacheByID = null;
        }
    }

    function listenToLightAgent() {
        //Listen to the advanced lighting agent.
        var item = sift({
            name: "Advanced Lighting",
            type: 9
        }, director.ItemTable)[0];
        
        if (item && advLightAgentId != item.id) {
            director.removeOnDataToUIListener(advLightAgentId, advLightListener);
            advLightAgentId = item.id;
            director.onDataToUI(advLightAgentId, advLightListener);            
        }        
    }
    director.on("onItemRemoved", listenToLightAgent);
    director.on("bOnItemAdded", listenToLightAgent);

    listenToLightAgent();
}


//commands
exports.getCommands = function (deviceId) {
    var commands = [];

    //PARAM:0 is \"SCENE_ID=0\" in composer.
    commands.push({
        label: "Activate Lighting Scene",
        display: "Activate Lighting Scene \"PARAM:0\"",
        command: "ACTIVATE_SCENE",
        params: [{
            name: "SCENE_ID",
            type: "LIST",
            valueType: "INTEGER",
            "valueSrc": {
                "method": "GET",
                "path": "/api/v1/agents/advanced_lighting"
            },
            valueField: "scene_id",
            valueDisplay: "{name}"
        }]
    });

    commands.push({
        label: "Deactivate Lighting Scene",
        display: "Deactivate Lighting Scene \"PARAM:0\"",
        command: "DEACTIVATE_SCENE",
        params: [{
            name: "SCENE_ID",
            type: "LIST",
            valueType: "INTEGER",
            "valueSrc": {
                "method": "GET",
                "path": "/api/v1/agents/advanced_lighting"
            },
            valueField: "scene_id",
            valueDisplay: "{name}"
        }]
    });

    commands.push({
        label: "Toggle Lighting Scene",
        display: "Toggle Lighting Scene \"PARAM:0\"",
        command: "TOGGLE_SCENE",
        params: [{
            name: "SCENE_ID",
            type: "LIST",
            valueType: "INTEGER",
            "valueSrc": {
                "method": "GET",
                "path": "/api/v1/agents/advanced_lighting"
            },
            valueField: "scene_id",
            valueDisplay: "{name}"
        }]
    });

    return Promise.resolve(commands);
}

//conditionals
exports.getConditionals = function (deviceId) {
    var conditionals = [];

    var cond = new ph.Conditional("Is Active", "If Lighting scene PARAM:0 is Active", "SCENE_ACTIVE").toJSON();
    cond.params = [];
    cond.params.push({
        name: "SCENE_ID",
        type: "LIST",
        valueType: "INTEGER",
        valueSrc: {
            "method": "GET",
            "path": "/api/v1/agents/advanced_lighting"
        },
        valueField: "scene_id",
        valueDisplay: "{name}"
    });
    conditionals.push(cond);

    cond = new ph.Conditional("Is Inactive", "If Lighting scene PARAM:0 is Inactive", "SCENE_INACTIVE").toJSON();
    cond.params = [];
    cond.params.push({
        name: "SCENE_ID",
        type: "LIST",
        valueType: "INTEGER",
        valueSrc: {
            "method": "GET",
            "path": "/api/v1/agents/advanced_lighting"
        },
        valueField: "scene_id",
        valueDisplay: "{name}"
    });
    conditionals.push(cond);

    return Promise.resolve(conditionals);
}

//CORE-4042 - need to make sure this list is up to date when filterCodeItem is called.
function getScenes(deviceId) {
    //    var item=getItem();
    var sceneCacheByID = {};
    return director.sendDeviceCommandPromise(deviceId, "GET_SCENE_LIST", {})
        .then(function (result) {
            var scenelist = rh.parser.toJson(result, {
                sanitize: false,
                object: true,
                coerce: true
            }).c4soap.scene_list;
            if (scenelist && scenelist.scene_info) scenelist = scenelist.scene_info;
            if (!scenelist) scenelist = [];
            if (!Array.isArray(scenelist)) scenelist = [scenelist];
            exports.scenesCache = scenelist;
            for (let scene of scenelist) {
                sceneCacheByID[scene.scene_id] = scene;
            }
            exports.sceneCacheByID = sceneCacheByID;
            return Promise.resolve(scenelist);
        })
}

function checkSceneCache() {
    if (exports.sceneCacheByID) return Promise.resolve(exports.sceneCacheByID);
    else return getScenes(advLightAgentId);
}

//events
exports.getEvents = function (deviceId, eventId) {

    var events = [];

    //scene 0 - Is Invoked - idevent: 4
    //scene 1 - Is Invoked - idevent: 9
    //scene 0 - Becomes Active - idevent: 0
    //scene 1 - Becomes Active - idevent: 5
    //scene 0 - Becomes Inactive - idevent: 1
    //scene 1 - Becomes Inactive - idevent: 6


    return getScenes(deviceId)
        .each(function (scene, i) {
            events.push({
                name: "When Lighting Scene " + scene.name + " is invoked",
                kind: "RADIO",
                eventId: scene.scene_id * 5 + 4,
                display: "When lighting scene " + scene.name + " is invoked"
            });
            events.push({
                name: "When Lighting Scene " + scene.name + " Becomes Active",
                kind: "RADIO",
                eventId: scene.scene_id * 5 + 0,
                display: "When lighting scene " + scene.name + " becomes active"
            });
            events.push({
                name: "When Lighting Scene " + scene.name + " Becomes Inactive",
                kind: "RADIO",
                eventId: scene.scene_id * 5 + 1,
                display: "When lighting scene " + scene.name + " becomes inactive"
            });
        })
        .then(function () {
            return events;
        });

}

//handle the special SCENE_ID={} syntax for scene commands converting ID to name
exports.buildCommandConditional = function (cond) {
    /* var name;
    if(cond.conditional) name = cond.conditional;
    else name=cond.command; */

    ph.formatCmdCondDisplay(cond); //replace PARAM:0 w/ args.

    cond.formattedDisplay = cond.formattedDisplay.replace(/\"(\d+)\"/, "\"SCENE_ID=$1\"")
}

exports.filterCodeItem = function (codeitem, deviceId) {
    //get the button names for this device.
    return checkSceneCache().then(() => {
        var matches = codeitem["display"].match(/SCENE_ID=(\d+)/);
        if (matches && matches.length > 1) {
            var scene = exports.sceneCacheByID[Number(matches[1])]
            var name = "MISSING"
            if (scene) {
                name = scene.name;
            }
            codeitem["display"] = codeitem["display"].replace(matches[0], name);
        }
        return Promise.resolve(codeitem["display"]);
    })
}