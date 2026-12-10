var _ = require("lodash");
var Promise = require("bluebird");
var rh = require.main.require("./routeHelper.js");
var ph = require.main.require("./programmingHelper.js");

var director = null;
var initialized = false;

var dsdc = null;

exports.init = function (pDirector) {
    if (initialized) return; //ignore init if already loaded and initialized.
    director = pDirector;
    if (!dsdc) dsdc = director.sendDeviceCommandPromise;
}

//commands
exports.getCommands = function (deviceId) {
    var commands = [];

    var item = director.ItemTableIndexedByDevice[deviceId];

    if (!item) return (Promise.resolve(commands));

    var capabilities = item.capabilities;

    commands.push({
        label: "Open",
        display: "Set the blind target level on NAME to Open",
        command: "SET_LEVEL_TARGET:LEVEL_TARGET_OPEN"
    });
    commands.push({
        label: "Close",
        display: "Set the blind target level on NAME to Closed",
        command: "SET_LEVEL_TARGET:LEVEL_TARGET_CLOSED"
    });
    commands.push({
        label: "Toggle",
        display: "Toggle the NAME",
        command: "TOGGLE"
    });

    if (capabilities.can_stop) {
        commands.push({
            label: "Stop Blinds",
            display: "Stop the NAME",
            command: "STOP"
        });
    }
    /*
       "can_stop": true,
       "has_level": true,
       "level_closed": 0,
       "level_discrete_control": true,
       "level_open": 100,
       "level_resolution": 1,
       "level_unknown": -1,
       "movement": 1
    */
    if (capabilities.level_discrete_control) {
        /*         
                var level_closed=0;
                var level_open=1
         */
        var level_closed_secondary = 0;
        var resolution = 1;
        if (capabilities.level_resolution) resolution = capabilities.level_resolution;
        if (capabilities.level_closed_secondary) level_closed_secondary = capabilities.level_closed_secondary;

        commands.push({
            label: "Set Blind target level",
            display: "Set blind target level on NAME to PARAM:0",
            command: "SET_LEVEL_TARGET",
            params: [{
                name: "LEVEL_TARGET",
                type: "RANGED_FLOAT",
                low: capabilities.level_closed,
                high: capabilities.level_open + level_closed_secondary,
                resolution: resolution,
                valueType: "STRING"
            }],
        });
    }



    return Promise.resolve(commands);
}

//conditionals
exports.getConditionals = function (deviceId) {
    var conditionals = [];

    var item = director.ItemTableIndexedByDevice[deviceId];

    conditionals.push(new ph.Conditional("Is Open", "If NAME is open at any level", "IF_OPEN", "RADIO").toJSON());
    conditionals.push(new ph.Conditional("Is Fully Open", "If NAME is fully open", "IF_FULLY_OPEN", "RADIO").toJSON());
    conditionals.push(new ph.Conditional("Is Fully Closed", "If NAME is fully closed", "IF_FULLY_CLOSED", "RADIO").toJSON());
    conditionals.push(new ph.Conditional("Is Moving", "If NAME is moving", "IF_MOVING", "RADIO").toJSON());
    conditionals.push(new ph.Conditional("Is Stopped", "If NAME is stopped", "IF_STOPPED", "RADIO").toJSON());

    conditionals.push(new ph.Conditional("If Level",
            "If NAME level is PARAM:0 PARAM:1",
            "IF_LEVEL")
        .addParamRanged("LEVEL", 0, 100, "INTEGER").toJSON());

    conditionals.push(new ph.Conditional("If Target Level",
            "If NAME target level is PARAM:0 PARAM:1",
            "IF_LEVEL_TARGET")
        .addParamRanged("LEVEL_TARGET", 0, 100, "INTEGER").toJSON());

    conditionals.push(new ph.Conditional("Is Opening", "If NAME is opening", "IF_OPENING", "RADIO").toJSON());
    conditionals.push(new ph.Conditional("Is Closing", "If NAME is closing", "IF_CLOSING", "RADIO").toJSON());

    if (!item) return (Promise.resolve(conditionals));

    return Promise.resolve(conditionals);
}

//loops
exports.getLoops = function (deviceId) {
    return exports.getConditionals(deviceId)
        .then(function (conditionals) {
            _.each(conditionals, function (conditional) {
                conditional.display = conditional.display.replace(/^If/, "While");
            })
            return conditionals;
        })
}

//events
exports.getEvents = function (deviceId, eventId) {

    var events = [];

    var item = director.ItemTableIndexedByDevice[deviceId];

    if (!item) return (Promise.resolve(events));

    var capabilities = item.capabilities;

    events.push({
        kind: "RADIO",
        eventId: 8,
        name: "Starts Opening",
        display: "When NAME starts opening"
    });
    events.push({
        kind: "RADIO",
        eventId: 9,
        name: "Starts Closing",
        display: "When NAME starts closing"
    });

    events.push({
        kind: "RADIO",
        eventId: 1,
        name: "Has Opened",
        display: "When NAME is opened to any level"
    });
    events.push({
        kind: "RADIO",
        eventId: 4,
        name: "Has Fully Opened",
        display: "When NAME is fully opened"
    });

    events.push({
        kind: "RADIO",
        eventId: 2,
        name: "Has Fully Closed",
        display: "When NAME is fully closed"
    });

    events.push({
        kind: "RADIO",
        eventId: 5,
        name: "Begins Moving",
        display: "When NAME begins moving"
    });

    if (capabilities.can_stop)
        events.push({
            name: "Stops",
            kind: "RADIO",
            eventId: 3,
            display: "When NAME has stopped"
        });

    events.push({
        kind: "RADIO",
        eventId: 6,
        name: "Level Changed",
        display: "When NAME level has changed"
    });
    events.push({
        kind: "RADIO",
        eventId: 7,
        name: "Target Level Changed",
        display: "When NAME target level has changed"
    });

    return Promise.resolve(events);

}

//handle the special blinds level target commands.
exports.buildCommandConditional = function (cond) {
    var name;
    if (cond.conditional) name = cond.conditional;
    else name = cond.command;

    //special programming commands for blinds  "SET_LEVEL_TARGET:LEVEL_TARGET_OPEN", "SET_LEVEL_TARGET:LEVEL_TARGET_CLOSED"  
    //regular "SET_LEVEL_TARGET" is handled via the usual path.
    var nameParts = name.split(/:/);
    if (nameParts.length == 2) {
        name = nameParts[0];
        var category = nameParts[1];

        if (name == "SET_LEVEL_TARGET" && category == "LEVEL_TARGET_OPEN")
            cond.params = [{
                "name": "LEVEL_TARGET_NAME",
                "type": "STRING",
                "value": "Open"
            }];

        if (name == "SET_LEVEL_TARGET" && category == "LEVEL_TARGET_CLOSED")
            cond.params = [{
                "name": "LEVEL_TARGET_NAME",
                "type": "STRING",
                "value": "Closed"
            }];

        ph.formatCmdCondDisplay(cond); //replace PARAM:0 w/ args.

        //        cond.params["type"]={"type": "STRING", "value": category };

        if (cond.conditional) cond.conditional = name;
        else cond.command = name;

    }
}