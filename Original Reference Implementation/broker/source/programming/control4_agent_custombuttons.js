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

exports.getButtonList = function (deviceId) {

    return director.sendDeviceCommandPromise(deviceId, "GET_ALL_SCREENS", {})
        .then(function (result) {
            /*<c4soap name="SendToDevice" seq="" result="1"><screens><screen roomid="0"><id>1</id><name>Fred</name><buttons><button><id>102</id><name>beep</name><title>button1</title></button><button><id>106</id><name>snorf</name><title>button3</title></button><button><id>104</id><name>quack</name><title>button2</title></button></buttons></screen><screen roomid="0"><id>2</id><name>screen2</name><buttons><button><id>202</id><name>fnord</name><title>button1</title></button></buttons></screen></screens></c4soap>*/
            var buttonList = rh.parser.toJson(result, {
                sanitize: false,
                object: true,
                coerce: true
            }).c4soap.screens;
            if (buttonList && buttonList.screen) buttonList = buttonList.screen;
            if (!buttonList) buttonList = [];
            if (!Array.isArray(buttonList)) buttonList = [buttonList];
            return Promise.resolve(buttonList);
        });
}

/*
{"evtName":"OnCodeItemAdded","idcodeitem":1,"iddevice":26614,"idevent":5001,"idparent":0,"idbefore":0,"type":1,"iddevcmdcond":100111,"displayname":"Press the custom button 'my button' on screen 'test' in all rooms","commandconditional":{"devicecommand":{"owneridtype":"agent","owneriditem":102,"command":"PRESS_BUTTON","params":{"param":[{"name":"ID","value":{"type":"INTEGER","static":102}}]}}},"idcreator":0}

{"evtName":"OnCodeItemAdded","idcodeitem":2,"iddevice":26614,"idevent":5001,"idparent":0,"idbefore":0,"type":1,"iddevcmdcond":100111,"displayname":"Release the custom button 'my button' on screen 'test' in all rooms","commandconditional":{"devicecommand":{"owneridtype":"agent","owneriditem":102,"command":"RELEASE_BUTTON","params":{"param":[{"name":"ID","value":{"type":"INTEGER","static":102}}]}}},"idcreator":0}
*/

//commands
exports.getCommands = function (deviceId) {
    var commands = [];

    return exports.getButtonList(deviceId)
        .then(function (rooms) {

            for (var i = 0; i < rooms.length; i++) {
                var room = rooms[i];
                var roomItem = director.ItemTableIndexedByDevice[room.roomid];
                var roomName = "all rooms";
                if (roomItem) roomName = roomItem.name;

                var buttons = room.buttons.button;
                if (buttons) {
                    if (!Array.isArray(buttons)) buttons = [buttons];
                } else
                    buttons = [];

                for (var j = 0; j < buttons.length; j++) {
                    var button = buttons[j];
                    //This needs to iterate over all the custom buttons.
                    commands.push({
                        label: "Press Custom Button",
                        display: "Press the custom button '" + button.name + "' on screen '" + room.name + "' in " + roomName,
                        command: "PRESS_BUTTON",
                        params: [{
                            name: "ID",
                            type: "HIDDEN",
                            value: button.id,
                            valueType: "INTEGER"
                        }]
                    })
                    commands.push({
                        label: "Release Custom Button",
                        display: "Release the custom button '" + button.name + "' on screen '" + room.name + "' in " + roomName,
                        command: "RELEASE_BUTTON",
                        params: [{
                            name: "ID",
                            type: "HIDDEN",
                            value: button.id,
                            valueType: "INTEGER"
                        }]
                    })
                }
            }
            return Promise.resolve(commands);
        })
};

//conditionals
exports.getConditionals = function () {
    var conditionals = [];

    return Promise.resolve(conditionals);
}

//events
exports.getEvents = function (deviceId, eventId) {

    var events = [];

    return exports.getButtonList(deviceId)
        .each(function (screen) {
            var buttons = screen.buttons.button;
            if (buttons) {
                if (!Array.isArray(buttons)) buttons = [buttons];
            } else buttons = [];

            for (let i = 0; i < buttons.length; i++) {
                var button = buttons[i];
                events.push({
                    name: "When custom button '" + button.name + "' on screen '" + screen.name + "' is pressed",
                    kind: "RADIO",
                    eventId: button.id,
                    display: "Select button '" + button.name + "'"
                });
                events.push({
                    name: "When custom button '" + button.name + "' on screen '" + screen.name + "' is released",
                    kind: "RADIO",
                    eventId: button.id + 1,
                    display: "Select button '" + button.name + "'"
                });
            }
        })
        .then(function () {
            return events;
        });

}