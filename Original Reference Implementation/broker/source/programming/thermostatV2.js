/*
Broker thermostatv2 programming

Copyright 2020 Wirepath Home Systems, LLC. All rights reserved.
*/
var _ = require("lodash");
var Promise = require("bluebird");
var rh = require.main.require("./routeHelper.js");
var ph = require.main.require("./programmingHelper.js");

var director = null;
var initialized = false;

var dsdc = null;

exports.init = function (pDirector) {
    if (initialized) return;  //ignore init if already loaded and initialized.
    director = pDirector;
    if (!dsdc) dsdc = director.sendDeviceCommandPromise;
}

var events = ["TEMPERATURE_CHANGED", //  100,
    "HEAT_SETPOINT_CHANGED", "COOL_SETPOINT_CHANGED", "HVACMODE_CHANGED", "FANMODE_CHANGED", "HOLDMODE_CHANGED", "HVAC_STATE_CHANGED", "FAN_STATE_CHANGED", "VACATION_MODE_CHANGED", "OUTDOOR_TEMPERATURE_CHANGED", "HUMIDITY_CHANGED", "HUMIDITY_MODE_CHANGED", "HUMIDITY_STATE_CHANGED", "HUMIDIFY_SETPOINT_CHANGED", "DEHUMIDIFY_SETPOINT_CHANGED", "MESSAGE_CHANGED", "PRESET_CHANGED", "SINGLE_SETPOINT_CHANGED"]; // starts at 100
function getEventId(name) {
    return events.indexOf(name) + 100;
}
function getEventIndex(ind) {
    return events[ind - 100];
}

var TStatCommand =
    ["SET_SCALE", "SET_SETPOINT_HEAT", "SET_SETPOINT_COOL", "SET_MODE_HVAC", "SET_MODE_FAN", "SET_MODE_HOLD", "SET_BUTTONS_LOCK", "SET_VACATION_MODE", "SET_VAC_SETPOINT_HEAT", "SET_VAC_SETPOINT_COOL", "SET_REMOTE_SENSOR", "INC_SETPOINT_HEAT", "DEC_SETPOINT_HEAT", "INC_SETPOINT_COOL", "DEC_SETPOINT_COOL", "SET_OUTDOORTEMPERATURE", "SET_MODE_HUMIDITY", "SET_SETPOINT_HUMIDIFY", "SET_SETPOINT_DEHUMIDIFY", "INC_SETPOINT_HUMIDIFY", "DEC_SETPOINT_HUMIDIFY", "INC_SETPOINT_DEHUMIDIFY", "DEC_SETPOINT_DEHUMIDIFY", "SET_PRESET", "SET_SETPOINT_SINGLE"];
function getCmdId(name) {
    return TStatCommand.indexOf(name) + 1;
}
function getCmdIndex(ind) {
    return TStatCommand[ind - 1];
}

var ConditionalNames =
    ["IF_TEMPERATURE", "IF_HEAT_SETPOINT", "IF_COOL_SETPOINT", "IF_HVAC_MODE", "IF_FAN_MODE", "IF_HOLD_MODE", "IF_HVAC_STATE", "IF_FAN_STATE", "IF_VACATION_MODE", "IF_OUTDOORTEMPERATURE", "IF_HUMIDITY", "IF_HUMIDITY_MODE", "IF_HUMIDITY_STATE", "IF_HUMIDIFY_SETPOINT", "IF_DEHUMIDIFY_SETPOINT", "IF_MESSAGE", "IF_SINGLE_SETPOINT", "IF_PRESET", "IF_OUTDOOR_TEMPERATURE"]; //starts at 1,
function getConditionalId(name) {
    return ConditionalNames.indexOf(name) + 1;
}
function getConditionalIndex(ind) {
    return ConditionalNames[ind - 1];
}

function trimResponse(deviceId, command, tag) {
    return director.sendDeviceCommandPromise(deviceId, command, {})
        .then(function (results) {
            var out = rh.trimResponseXMLArray(results, tag);
            return out;
        })
}

//The get_setup / get_state calls are called for when you query commands, conditionals and events.  
//We cache them for a short time so this doesn't flog director unnecessarily.
var queueAndThrottle = require('../queueAndThrottle.js');
var statusQueue = queueAndThrottle.cacheWithArgs({
	cachedFunction: getStatusState,
	cacheName:"getStatusState",
	cacheTimeout:2500});

function getStatusState(deviceId) {
    var promises = [
        trimResponse(deviceId, "GET_SETUP", "thermostat_setup"),
        trimResponse(deviceId, "GET_STATE", "thermostat_state"),
        //        trimResponse(deviceId,"GET_PRESETS","presets.preset")
    ];

    return Promise.all(promises)
}

function tstatVariableListener(evt) {
    if(evt.idvariable==1012) {
        //tstat scale changed.  regenerate programming.
        var item=director.ItemTableIndexedByDevice[evt.iddevice];
        if(item && item.proxy=='thermostatV2') { //item can be undefined when adding a new room/thermostat before the project is reparsed.
            setImmediate(function() {director.emit("bOnItemDataChanged",item); });
        }
    }
}

function registerVariableListeners(deviceId) {
    //only register a single listener for all thermostats.
    if(director.listeners("OnVariableChanged").indexOf(tstatVariableListener)==-1) {
        director.on("OnVariableChanged",tstatVariableListener);
    }
}

//commands
exports.getCommands = function (deviceId) {
    var commands = [];

    var item = director.ItemTableIndexedByDevice[deviceId];

    if (!item) return (Promise.resolve(commands));

    registerVariableListeners(deviceId);

 /*   
    var promises = [
        trimResponse(deviceId, "GET_SETUP", "thermostat_setup"),
        trimResponse(deviceId, "GET_STATE", "thermostat_state"),
        //        trimResponse(deviceId,"GET_PRESETS","presets.preset")
    ];

    return Promise.all(promises)*/
    return statusQueue.enqueue(deviceId)        
        .then(function (tstatData) {

            var setup = tstatData[0];
            var state = tstatData[1];
            //        var presets=tstatData[2];

            /*
            setup={
                "can_calibrate": false,
                "can_change_scale": true,
                "can_cool": true,
                "can_dehumidify": false,
                "can_heat": true,
                "can_humidify": false,
                "can_lock_buttons": false,
                "can_preset": true,
                "can_preset_schedule": true,
                "current_temperature_max_c": 50,
                "current_temperature_max_f": 120,
                "current_temperature_min_c": -40,
                "current_temperature_min_f": -40,
                "current_temperature_res_c": 0.5,
                "current_temperature_res_f": 1,
                "current_temperature_resolution_c": 0.5,
                "current_temperature_resolution_f": 1,
                "fan_modes": "On,Auto,Circulate",
                "fan_states": "Off,On",
                "has_connection_status": true,
                "has_extras": true,
                "has_humidity": true,
                "has_outdoor_temperature": false,
                "has_remote_sensor": false,
                "has_single_setpoint": false,
                "has_temperature": true,
                "has_vacation_mode": false,
                "hold_modes": "",
                "humidity_modes": "Off",
                "humidity_states": "Off,Humidifying Equipment Wait,Humidifying,Dehumidifying Equipment Wait,Dehumidfying,Dehumidifying by Overcooling",
                "hvac_modes": "Off,Heat,Cool,Auto",
                "hvac_states": "Off,Equipment Wait Heat,Stage 1 Heat,Stage 1 and 2 Heat,Comp 1 Heat,Comp 1 and 2 Heat,Aux Heat 1,Aux Heat 2,Comp 1 with Elec Heat 1,Comp 1 with Elec Heat 2,Comp 1 and 2 with Elec Heat 1,Comp 1 and 2 with Elec Heat 2,Elec Heat 1,Elec Heat 2,Equipment Wait Cool,Stage 1 Cool,Stage 1 and 2 Cool,Comp 1 Cool,Comp 1 and 2 Cool",
                "is_connected": true,
                "preset_fields": {
                    "field": [
                        {
                            "$t": "",
                            "id": "heat_setpoint_f",
                            "label": "Heat Below",
                            "max": 90,
                            "min": 40,
                            "res": 1,
                            "type": "number"
                        },
                        {
                            "$t": "",
                            "id": "heat_setpoint_c",
                            "label": "Heat Below",
                            "max": 32,
                            "min": 4,
                            "res": 0.5,
                            "type": "number"
                        },
                        {
                            "$t": "",
                            "id": "cool_setpoint_f",
                            "label": "Cool Above",
                            "max": 99,
                            "min": 50,
                            "res": 1,
                            "type": "number"
                        },
                        {
                            "$t": "",
                            "id": "cool_setpoint_c",
                            "label": "Cool Above",
                            "max": 37,
                            "min": 10,
                            "res": 0.5,
                            "type": "number"
                        },
                        {
                            "$t": "",
                            "deadband": 3,
                            "id": "auto_setpoints_f",
                            "label": "Heat Below",
                            "label2": "Cool Above",
                            "max": 90,
                            "max2": 99,
                            "min": 40,
                            "min2": 50,
                            "res": 1,
                            "res2": 1,
                            "type": "doublenumber"
                        },
                        {
                            "$t": "",
                            "deadband": 1.5,
                            "id": "auto_setpoints_c",
                            "label": "Heat Below",
                            "label2": "Cool Above",
                            "max": 32,
                            "max2": 37,
                            "min": 4,
                            "min2": 10,
                            "res": 0.5,
                            "res2": 0.5,
                            "type": "doublenumber"
                        },
                        {
                            "id": "fan_mode",
                            "label": "Fan Mode",
                            "list": {
                                "item": [
                                    {
                                        "$t": "",
                                        "text": "On",
                                        "value": "On"
                                    },
                                    {
                                        "$t": "",
                                        "text": "Auto",
                                        "value": "Auto"
                                    },
                                    {
                                        "$t": "",
                                        "text": "Circulate",
                                        "value": "Circulate"
                                    }
                                ]
                            },
                            "type": "list"
                        },
                        {
                            "default": 1,
                            "id": "vacation",
                            "label": "Vacation Preset",
                            "list": {
                                "item": {
                                    "$t": "",
                                    "text": true,
                                    "value": 1
                                }
                            },
                            "type": "list"
                        }
                    ]
                },
                "preset_names": "Comfort,Away,Sleep,Vacation",
                "setpoint_cool_max_c": 37,
                "setpoint_cool_max_f": 99,
                "setpoint_cool_min_c": 10,
                "setpoint_cool_min_f": 50,
                "setpoint_cool_resolution_c": 0.5,
                "setpoint_cool_resolution_f": 1,
                "setpoint_heat_max_c": 32,
                "setpoint_heat_max_f": 90,
                "setpoint_heat_min_c": 4,
                "setpoint_heat_min_f": 40,
                "setpoint_heat_resolution_c": 0.5,
                "setpoint_heat_resolution_f": 1,
                "setpoint_heatcool_deadband_c": [
                    1.5,
                    1.5
                ],
                "setpoint_heatcool_deadband_f": [
                    3,
                    3
                ]
            }
            state= { scale: 'FAHRENHEIT',
              current_temperature_f: 79,
              current_temperature_c: 26,
              setpoint_heat_f: 49,
              setpoint_heat_c: 9.5,
              setpoint_cool_f: 86,
              setpoint_cool_c: 30,
              message: '',
              hvac_mode: 'Auto',
              fan_mode: 'Auto',
              hvac_state: 'Off',
              fan_state: 'Off',
              preset: '',
              humidity: 54,
              humidity_mode: 'Off',
              setpoint_humidity_deadband: 10,
              humidity_state: 'Off',
              in_drlc_event: false }
            presets=[ { name: 'Comfort',
                preset_fields: '<preset_fields><field id="fan_mode" value="Circulate"/><field id="heat_setpoint_f" value="70"/><field id="cool_setpoint_f" value="73"/><field id="heat_setpoint_c" value="21"/><field id="cool_setpoint_c" value="23"/></preset_fields>',
                '$t': '' },
              { name: 'Away',
                preset_fields: '<preset_fields><field id="fan_mode" value="Circulate"/><field id="heat_setpoint_f" value="63"/><field id="cool_setpoint_f" value="78"/><field id="heat_setpoint_c" value="17"/><field id="cool_setpoint_c" value="25.5"/></preset_fields>',
                '$t': '' },
              { name: 'Sleep',
                preset_fields: '<preset_fields><field id="fan_mode" value="Circulate"/><field id="heat_setpoint_f" value="66"/><field id="cool_setpoint_f" value="76"/><field id="heat_setpoint_c" value="19"/><field id="cool_setpoint_c" value="24.5"/></preset_fields>',
                '$t': '' },
              { name: 'Vacation',
                preset_fields: '<preset_fields><field id="fan_mode" value="Auto"/>     <field id="heat_setpoint_f" value="55"/><field id="cool_setpoint_f" value="90"/><field id="vacation" value="1"/><field id="heat_setpoint_c" value="13"/><field id="cool_setpoint_c" value="32"/></preset_fields>',
                '$t': '' } ]
              */

            if (typeof (setup.can_change_scale) == "undefined" || setup.can_change_scale == true) {
                commands.push({
                    label: "Set Scale", display: "Set the units scale on NAME to PARAM:0", id: getCmdId("SET_SCALE"), command: "SET_SCALE",
                    params: [{ name: "SCALE", type: "LIST", values: [{ "display": "Celsius", "value": "Celsius" }, { "display": "Fahrenheit", "value": "Fahrenheit" }], valueField: "value", valueDisplay: "{display}", valueType: "STRING" }]
                });

            }

            if (setup.can_heat) {
                var heat_resolution = state.scale[0] == "F" ? setup.setpoint_heat_resolution_f : setup.setpoint_heat_resolution_c;
                var heat_min_scale = state.scale[0] == "F" ? setup.setpoint_heat_min_f : setup.setpoint_heat_min_c;
                var heat_max_scale = state.scale[0] == "F" ? setup.setpoint_heat_max_f : setup.setpoint_heat_max_c;

                commands.push({
                    label: "Set Heat setpoint to", display: "Set the heat setpoint on NAME to PARAM:0 " + state.scale[0], id: getCmdId("SET_SETPOINT_HEAT"), command: "SET_SETPOINT_HEAT",
                    params: [
                        { name: state.scale, type: "RANGED_FLOAT", low: heat_min_scale, high: heat_max_scale, resolution: heat_resolution, valueType: "STRING" }
                    ]
                });

                commands.push({ label: "Increment Heat Setpoint", display: "Increment the heat setpoint on NAME", id: getCmdId("INC_SETPOINT_HEAT"), command: "INC_SETPOINT_HEAT" });
                commands.push({ label: "Decrement Heat Setpoint", display: "Decrement the heat setpoint on NAME", id: getCmdId("DEC_SETPOINT_HEAT"), command: "DEC_SETPOINT_HEAT" });
            }

            if (setup.can_cool == true) {
                var cool_resolution = state.scale[0] == "F" ? setup.setpoint_cool_resolution_f : setup.setpoint_cool_resolution_c;
                var cool_min_scale = state.scale[0] == "F" ? setup.setpoint_cool_min_f : setup.setpoint_cool_min_c;
                var cool_max_scale = state.scale[0] == "F" ? setup.setpoint_cool_max_f : setup.setpoint_cool_max_c;

                commands.push({
                    label: "Set Cool setpoint to", display: "Set the cool setpoint on NAME to PARAM:0 " + state.scale[0], id: getCmdId("SET_SETPOINT_COOL"), command: "SET_SETPOINT_COOL",
                    params: [
                        { name: state.scale, type: "RANGED_FLOAT", low: cool_min_scale, high: cool_max_scale, resolution: cool_resolution, valueType: "STRING" }
                    ]
                });
                commands.push({ label: "Increment Cool Setpoint", display: "Increment the cool setpoint on NAME", id: getCmdId("INC_SETPOINT_COOL"), command: "INC_SETPOINT_COOL" });
                commands.push({ label: "Decrement Cool Setpoint", display: "Decrement the cool setpoint on NAME", id: getCmdId("DEC_SETPOINT_COOL"), command: "DEC_SETPOINT_COOL" });
            }

            if (setup.has_single_setpoint == true) {
                var single_resolution = state.scale[0] == "F" ? setup.setpoint_single_resolution_f : setup.setpoint_single_resolution_c;
                var single_min_scale = state.scale[0] == "F" ? setup.setpoint_single_min_f : setup.setpoint_single_min_c;
                var single_max_scale = state.scale[0] == "F" ? setup.setpoint_single_max_f : setup.setpoint_single_max_c;

                commands.push({
                    label: "Set Single setpoint to", display: "Set the single setpoint on NAME to PARAM:0 " + state.scale[0], id: getCmdId("SET_SETPOINT_SINGLE"), command: "SET_SETPOINT_SINGLE",
                    params: [
                        { name: state.scale, type: "RANGED_FLOAT", low: single_min_scale, high: single_max_scale, resolution: single_resolution, valueType: "STRING" }
                    ]
                });
            }

            if (setup.hvac_modes && setup.hvac_modes.length > 0) {
                var modes = ph.buildValueIdListFromCSV(setup.hvac_modes);
                commands.push({
                    label: "Set HVAC Mode to", display: "Set the system mode on NAME to PARAM:0", id: getCmdId("SET_MODE_HVAC"), command: "SET_MODE_HVAC",
                    params: [{ name: "MODE", type: "LIST", values: modes, valueField: "value", valueDisplay: "{display}", valueType: "STRING" }]
                });

            }

            if (setup.fan_modes && setup.fan_modes.length > 0) {
                var modes = ph.buildValueIdListFromCSV(setup.fan_modes);
                commands.push({
                    label: "Set Fan Mode to", display: "Set the fan mode on NAME to PARAM:0", id: getCmdId("SET_MODE_FAN"), command: "SET_MODE_FAN",
                    params: [{ name: "MODE", type: "LIST", values: modes, valueField: "value", valueDisplay: "{display}", valueType: "STRING" }]
                });
            }

            if (setup.hold_modes && setup.hold_modes.length > 0) {
                var modes = ph.buildValueIdListFromCSV(setup.hold_modes);
                commands.push({
                    label: "Set Hold Mode to", display: "Set the hold mode on NAME to PARAM:0", id: getCmdId("SET_MODE_HOLD"), command: "SET_MODE_HOLD",
                    params: [{ name: "MODE", type: "LIST", values: modes, valueField: "value", valueDisplay: "{display}", valueType: "STRING" }]
                });
            }

//            console.log("TODO can_lock_buttons, has_vacation_mode: find a driver that tests this");
            if (setup.can_lock_buttons) {
                commands.push({
                    label: "Set Buttons Lock to", display: "Set buttons locked on NAME to PARAM:0", id: getCmdId("SET_BUTTONS_LOCK"), command: "SET_BUTTONS_LOCK",
                    params: [{ name: "LOCK", type: "LIST", values: [{ "display": "On", "value": "On" }, { "display": "Off", "value": "Off" }], valueField: "value", valueDisplay: "{display}", valueType: "STRING" }]
                });
            }

            if (setup.has_vacation_mode) {
                commands.push({
                    label: "Set Vacation Mode to", display: "Set vacation mode on NAME to PARAM:0", id: getCmdId("SET_VACATION_MODE"), command: "SET_VACATION_MODE",
                    params: [{ name: "MODE", type: "LIST", values: [{ "display": "On", "value": "On" }, { "display": "Off", "value": "Off" }], valueField: "value", valueDisplay: "{display}", valueType: "STRING" }]
                });
            }

            if (setup.humidity_modes && setup.humidity_modes.length > 0) {
                var modes = ph.buildValueIdListFromCSV(setup.humidity_modes);
                commands.push({
                    label: "Set Humidity Mode to", display: "Set the humidity mode on NAME to PARAM:0", id: getCmdId("SET_MODE_HUMIDITY"), command: "SET_MODE_HUMIDITY",
                    params: [{ name: "MODE", type: "LIST", values: modes, valueField: "value", valueDisplay: "{display}", valueType: "STRING" }]
                });
            }

            if (setup.can_humidify) {
                commands.push({ label: "Increment Humidify Setpoint", display: "Increment the humidify setpoint on NAME", id: getCmdId("INC_SETPOINT_HUMIDIFY"), command: "INC_SETPOINT_HUMIDIFY" });
                commands.push({ label: "Decrement Humidify Setpoint", display: "Decrement the humidify setpoint on NAME", id: getCmdId("DEC_SETPOINT_HUMIDIFY"), command: "DEC_SETPOINT_HUMIDIFY" });
            }
            if (setup.can_dehumidify) {
                commands.push({ label: "Increment Dehumidify Setpoint", display: "Increment the dehumidify setpoint on NAME", id: getCmdId("INC_SETPOINT_DEHUMIDIFY"), command: "INC_SETPOINT_DEHUMIDIFY" });
                commands.push({ label: "Decrement Dehumidify Setpoint", display: "Decrement the dehumidify setpoint on NAME", id: getCmdId("DEC_SETPOINT_DEHUMIDIFY"), command: "DEC_SETPOINT_DEHUMIDIFY" });
            }

            if (setup.preset_names && setup.preset_names.length > 0) {
                var presets = setup.preset_names.split(",");
                for (var i = 0; i < presets.length; i++) {
                    var mode = presets[i];
                    presets[i] = { "value": mode, "display": mode };
                }
                commands.push({
                    label: "Set Preset", display: "Set the Preset on NAME to PARAM:0", id: getCmdId("SET_PRESET"), command: "SET_PRESET",
                    params: [{ name: "NAME", type: "LIST", values: presets, valueField: "value", valueDisplay: "{display}", valueType: "STRING" }]
                });

            }

            return Promise.resolve(commands);
        })
}

//events
exports.getEvents = function (deviceId, eventId) {

    var events = [];

    //rb_HeatSetpointChanged.Enabled = m_driver.CanHeat;
    //rb_CoolSetpointChanged.Enabled = m_driver.CanCool;
    //rb_HVACModeChanged.Enabled = m_driver.HasHoldModes;
    //rb_FanModeChanged.Enabled = m_driver.HasFanModes;
    //rb_HoldModeChanged.Enabled = m_driver.HasHoldModes;
    //rb_HVAStateChanged.Enabled = m_driver.HasHVACStates;
    //rb_FanStateChanged.Enabled = m_driver.HasFanStates;
    //rb_HumidityStateChanged.Enabled = m_driver.CanHumidify || m_driver.CanDehumidify;
    //rb_VacationModeChanged.Enabled = m_driver.HasVacationMode;
    //rb_HumidityChanged.Enabled = m_driver.HasHumidity;
    //rb_HumidityModeChanged.Enabled = m_driver.CanHumidify || m_driver.CanDehumidify;
    //rb_HumidifySetpointChanged.Enabled = m_driver.CanHumidify;
    //rb_DehumidifySetpointChanged.Enabled = m_driver.CanDehumidify;
    //rb_OutdoorTemperatureChanged.Enabled = m_driver.HasOutdoorTemperature;
    //rb_PresetChanged.Enabled = m_driver.CanPresetSchedule;
    //rb_Single_Setpoint_Changed.Enabled = m_driver.HasSingleSetpoint;

    var item = director.ItemTableIndexedByDevice[deviceId];

    if (!item) return (Promise.resolve(commands));

/*    var promises = [
        trimResponse(deviceId, "GET_SETUP", "thermostat_setup"),
        trimResponse(deviceId, "GET_STATE", "thermostat_state"),
        //        trimResponse(deviceId,"GET_PRESETS","presets.preset")
    ];

    return Promise.all(promises)
*/
    return statusQueue.enqueue(deviceId)        
        .then(function (tstatData) {
            var setup = tstatData[0];
            var state = tstatData[1];

            events.push({ name: "Temperature Changed", kind: "RADIO", eventId: getEventId("TEMPERATURE_CHANGED"), display: "When NAME changes temperature" });

            if (setup.can_heat) {
                events.push({ name: "Heat Setpoint Changed", kind: "RADIO", eventId: getEventId("HEAT_SETPOINT_CHANGED"), display: "When the heat setpoint changes on NAME" });
            }

            if (setup.can_cool) {
                events.push({ name: "Cool Setpoint Changed", kind: "RADIO", eventId: getEventId("COOL_SETPOINT_CHANGED"), display: "When the cool setpoint changes on NAME" });
            }

            if (setup.has_single_setpoint == true) {
                events.push({ name: "Single Setpoint Changed", kind: "RADIO", eventId: getEventId("SINGLE_SETPOINT_CHANGED"), display: "When the single setpoint changes on NAME" });
            }

            if (setup.hvac_modes && setup.hvac_modes.length > 0) {
                events.push({ name: "HVAC Mode Changed", kind: "RADIO", eventId: getEventId("HVACMODE_CHANGED"), display: "When the HVAC mode changes on NAME" });
            }

            if (setup.fan_modes && setup.fan_modes.length > 0) {
                events.push({ name: "Fan Mode Changed", kind: "RADIO", eventId: getEventId("FANMODE_CHANGED"), display: "When the fan mode changes on NAME" });
            }

            if (setup.hold_modes && setup.hold_modes.length > 0) {
                events.push({ name: "Hold Mode Changed", kind: "RADIO", eventId: getEventId("HOLDMODE_CHANGED"), display: "When the hold mode changes on NAME" });
            }

            if (setup.hvac_states && setup.hvac_states.length > 0) {
                events.push({ name: "HVAC State Changed", kind: "RADIO", eventId: getEventId("HVAC_STATE_CHANGED"), display: "When the HVAC state changes on NAME" });
            }

            if (setup.fan_states && setup.fan_states.length > 0) {
                events.push({ name: "Fan State Changed", kind: "RADIO", eventId: getEventId("FAN_STATE_CHANGED"), display: "When the fan state changes on NAME" });
            }

            if (setup.has_vacation_mode == true) {
                events.push({ name: "Vacation Mode Changed", kind: "RADIO", eventId: getEventId("VACATION_MODE_CHANGED"), display: "When the vacation mode changes on NAME" });
            }

            if (setup.has_outdoor_temperature == true) {
                events.push({ name: "Outdoor Temperature Changed", kind: "RADIO", eventId: getEventId("OUTDOOR_TEMPERATURE_CHANGED"), display: "When NAME changes outdoor temperature" });
            }

            if (setup.has_humidity == true) {
                events.push({ name: "Humidity Changed", kind: "RADIO", eventId: getEventId("HUMIDITY_CHANGED"), display: "When NAME changes humidity" });
            }

            if (setup.has_humidity == true) {
                events.push({ name: "Humidity Changed", kind: "RADIO", eventId: getEventId("HUMIDITY_CHANGED"), display: "When NAME changes humidity" });
            }

            if (setup.can_dehumidify || setup.can_humidify) {
                events.push({ name: "Humidity Mode Changed", kind: "RADIO", eventId: getEventId("HUMIDITY_MODE_CHANGED"), display: "When NAME changes humidity mode" });
            }

            if (setup.humidity_states && setup.humidity_states.length > 0) {
                events.push({ name: "Humidity State Changed", kind: "RADIO", eventId: getEventId("HUMIDITY_STATE_CHANGED"), display: "When NAME changes humidity state" });
            }

            if (setup.can_humidify) {
                events.push({ name: "Humidify Setpoint Changed", kind: "RADIO", eventId: getEventId("HUMIDIFY_SETPOINT_CHANGED"), display: "When the humidify setpoint changes on NAME" });
            }

            if (setup.can_dehumidify) {
                events.push({ name: "Dehumidify Setpoint Changed", kind: "RADIO", eventId: getEventId("DEHUMIDIFY_SETPOINT_CHANGED"), display: "When the dehumidify setpoint changes on NAME" });
            }

            events.push({ name: "Message Changed", kind: "RADIO", eventId: getEventId("MESSAGE_CHANGED"), display: "When the message changes on NAME" })

            if (setup.preset_names && setup.preset_names.length > 0) {
                events.push({ name: "Current Preset Changed", kind: "RADIO", eventId: getEventId("PRESET_CHANGED"), display: "When the current preset changes on NAME" });
            }

            return Promise.resolve(events);
        })

}

/*
<c4soap name="OnCodeItemAdded" result="0" async="1"><param name="idcodeitem" type="ulong">8</param><param name="iddevice" type="ulong">1</param><param name="idevent" type="ulong">1</param><param name="idparent" type="ulong">0</param><param name="idbefore" type="ulong">0</param><param name="type" type="ulong">2</param><param name="iddevcmdcond" type="ulong">549</param><param name="displayname" type="string">If the Heat setpoint on NAME is Equal To 10C</param><param name="commandconditional" type="xml"><deviceconditional owneridtype="" owneriditem="-1"><name>IF_HEAT_SETPOINT</name><conditional>EQUAL</conditional><params><param><name>TEMPERATURE</name><value type="STRING">\x0a<static>2826.5</static></value>\x0a</param>\x0a</params></deviceconditional></param></c4soap>
*/
function buildIfTemp(testName, name, cond) {
    //We handle the conversion to K * 10
    if (name == testName + ":C") {
        var temperature = ph.getParam(cond.params, "TEMPERATURE");
        temperature.display = temperature.value; //gets passed back out
        temperature.value = CtoK(Number(temperature.value)) * 10;
    }

    //We handle the conversion to K * 10
    if (name == testName + ":F") {
        var temperature = ph.getParam(cond.params, "TEMPERATURE");
        temperature.display = temperature.value; //gets passed back out
        temperature.value = FtoK(Number(temperature.value)) * 10;
    }
}

//some conditionals require broker to convert values to degC * 10
//handle those here; forward the rest back to programmingHelper
exports.buildCommandConditional = function (cond) {
    //given the json params back from the UI, convert to something the CONDITIONAL_XML syntax can deal with.
    var name;
    name = cond.conditional;

    if(name) {
        buildIfTemp("IF_TEMPERATURE", name, cond);
        buildIfTemp("IF_HEAT_SETPOINT", name, cond);
        buildIfTemp("IF_COOL_SETPOINT", name, cond);
        buildIfTemp("IF_SINGLE_SETPOINT", name, cond);

        var conditionalname = name.split(/:/)[0]; //pull off first part of name
        cond.conditional = conditionalname; //send it back to programmingHelper
    }
}


function toC(f) {
    var c = (f - 32) * 5 / 9;
    return Math.round(c * 1000) / 1000; //round to .001
}

function CtoK(c) {
    return c + 273.15;
}

function FtoK(f) {
    return toC(f) + 273.15;
}

//conditionals
exports.getConditionals = function (deviceId) {
    var conditionals = [];

    var item = director.ItemTableIndexedByDevice[deviceId];

    if (!item) return (Promise.resolve(conditionals));

/*    var promises = [
        trimResponse(deviceId, "GET_SETUP", "thermostat_setup"),
        trimResponse(deviceId, "GET_STATE", "thermostat_state"),
        //        trimResponse(deviceId,"GET_PRESETS","presets.preset")
    ];

    return Promise.all(promises)
*/
    return statusQueue.enqueue(deviceId)        
        .then(function (tstatData) {
            var setup = tstatData[0];
            var state = tstatData[1];

            var current_resolution = state.scale[0] == "F" ? setup.current_temperature_resolution_f : setup.current_temperature_resolution_c;
            var current_temperature_min = state.scale[0] == "F" ? setup.current_temperature_min_f : setup.current_temperature_min_c;
            var current_temperature_max = state.scale[0] == "F" ? setup.current_temperature_max_f : setup.current_temperature_max_c;

            //{"evtName":"OnCodeItemAdded","idcodeitem":1,"iddevice":548,"idevent":1,"idparent":0,"idbefore":0,"type":2,"iddevcmdcond":549,
            //"displayname":"If the Temperature on NAME is Equal To 81F","commandconditional":{"deviceconditional":{"owneridtype":"","owneriditem":-1,
            //"name":"IF_TEMPERATURE","conditional":"EQUAL","params":{"param":[{"name":"TEMPERATURE","value":{"type":"STRING","static":3003.72}}]}}}
            conditionals.push(new ph.Conditional("Temperature is",
                "If Temperature on NAME is PARAM:0 To PARAM:1" + state.scale[0],
                "IF_TEMPERATURE:" + state.scale[0])
                .addComparisonConditional()
                .addParamRanged("TEMPERATURE", current_temperature_min, current_temperature_max, "FLOAT", current_resolution).toJSON());

            if (setup.can_heat == true) {
                var heat_resolution = state.scale[0] == "F" ? setup.setpoint_heat_resolution_f : setup.setpoint_heat_resolution_c;
                var heat_min_scale = state.scale[0] == "F" ? setup.setpoint_heat_min_f : setup.setpoint_heat_min_c;
                var heat_max_scale = state.scale[0] == "F" ? setup.setpoint_heat_max_f : setup.setpoint_heat_max_c;

                conditionals.push(new ph.Conditional("Heat Setpoint is",
                    "If NAME heat setpoint is PARAM:0 PARAM:1" + state.scale[0],
                    "IF_HEAT_SETPOINT:" + state.scale[0])
                    .addComparisonConditional()
                    .addParamRanged("TEMPERATURE", heat_min_scale, heat_max_scale, "FLOAT", heat_resolution).toJSON());
            }

            if (setup.can_cool == true) {
                var cool_resolution = state.scale[0] == "F" ? setup.setpoint_cool_resolution_f : setup.setpoint_cool_resolution_c;
                var cool_min_scale = state.scale[0] == "F" ? setup.setpoint_cool_min_f : setup.setpoint_cool_min_c;
                var cool_max_scale = state.scale[0] == "F" ? setup.setpoint_cool_max_f : setup.setpoint_cool_max_c;

                conditionals.push(new ph.Conditional("Cool Setpoint is",
                    "If NAME cool setpoint is PARAM:0 PARAM:1" + state.scale[0],
                    "IF_COOL_SETPOINT:" + state.scale[0])
                    .addComparisonConditional()
                    .addParamRanged("TEMPERATURE", cool_min_scale, cool_max_scale, "FLOAT", cool_resolution).toJSON());
            }

            if (setup.has_single_setpoint == true) {
                var single_resolution = state.scale[0] == "F" ? setup.setpoint_single_resolution_f : setup.setpoint_single_resolution_c;
                var single_min_scale = state.scale[0] == "F" ? setup.setpoint_single_min_f : setup.setpoint_single_min_c;
                var single_max_scale = state.scale[0] == "F" ? setup.setpoint_single_max_f : setup.setpoint_single_max_c;

                conditionals.push(new ph.Conditional("Single Setpoint is",
                    "If NAME singl setpoint is PARAM:0 PARAM:1" + state.scale[0],
                    "IF_COOL_SETPOINT:" + state.scale[0])
                    .addComparisonConditional()
                    .addParamRanged("TEMPERATURE", single_min_scale, single_max_scale, "FLOAT", single_resolution).toJSON());
            }

            //{"evtName":"OnCodeItemAdded","idcodeitem":5,"iddevice":1,"idevent":1,"idparent":0,"idbefore":0,"type":2,"iddevcmdcond":549,
            //"displayname":"If the HVAC mode on NAME is Off","commandconditional":{"deviceconditional":{"owneridtype":"","owneriditem":-1,
            //"name":"IF_HVAC_MODE","params":{"param":[{"name":"MODE","value":{"type":"STRING","static":"Off"}}]}}}}
            if (setup.hvac_modes && setup.hvac_modes.length > 0) {
                var modes = ph.buildValueIdListFromCSV(setup.hvac_modes);
                conditionals.push(new ph.Conditional("HVAC Mode is",
                    "If the HVAC mode on NAME is PARAM:0", "IF_HVAC_MODE")
                    .addParam("MODE", "LIST", "STRING", modes).toJSON());
            }
            if (setup.fan_modes && setup.fan_modes.length > 0) {
                var modes = ph.buildValueIdListFromCSV(setup.fan_modes);
                conditionals.push(new ph.Conditional("Fan Mode is",
                    "If the Fan mode on NAME is PARAM:0", "IF_FAN_MODE")
                    .addParam("MODE", "LIST", "STRING", modes).toJSON());
            }
            if (setup.hold_modes && setup.hold_modes.length > 0) {
                var modes = ph.buildValueIdListFromCSV(setup.hold_modes);
                conditionals.push(new ph.Conditional("Hold Mode is",
                    "If the hold mode on NAME is PARAM:0", "IF_HOLD_MODE")
                    .addParam("MODE", "LIST", "STRING", modes).toJSON());
            }
            if (setup.hvac_states && setup.hvac_states.length > 0) {
                var modes = ph.buildValueIdListFromCSV(setup.hvac_states);
                conditionals.push(new ph.Conditional("HVAC State is",
                    "If the HVAC state on NAME is PARAM:0", "IF_HVAC_STATE")
                    .addParam("MODE", "LIST", "STRING", modes).toJSON());
            }
            if (setup.fan_states && setup.fan_states.length > 0) {
                var states = ph.buildValueIdListFromCSV(setup.fan_states);
                conditionals.push(new ph.Conditional("Fan State is",
                    "If the fan state on NAME is PARAM:0", "IF_FAN_STATE")
                    .addParam("STATE", "LIST", "STRING", states).toJSON());
            }
            if (setup.has_vacation_mode) {
                var modes = ph.buildValueIdListFromCSV("Off,On");
                conditionals.push(new ph.Conditional("Vacation Mode is",
                    "If the vacation mode on NAME is PARAM:0", "IF_VACATION_MODE")
                    .addParam("MODE", "LIST", "STRING", modes).toJSON());
            }
            //"displayname":"If the Humidity on NAME is Equal To 56%","commandconditional":{"deviceconditional":{"owneridtype":"",
            //"owneriditem":-1,"name":"IF_HUMIDITY","conditional":"EQUAL","params":{"param":[{"name":"HUMIDITY","value":{"type":"STRING","static":56}}]}}}}

            if (setup.has_humidity) {
                conditionals.push(new ph.Conditional("Humidity is",
                    "If the Humidity on NAME is PARAM:0 To PARAM:1%",
                    "IF_HUMIDITY")
                    .addComparisonConditional()
                    .addParamRanged("HUMIDITY", 0, 100, "INTEGER", 1).toJSON());
            }

            if (setup.humidity_modes && setup.humidity_modes.length > 0) {
                var modes = ph.buildValueIdListFromCSV(setup.humidity_modes);
                if (modes.length > 1) {
                    conditionals.push(new ph.Conditional("Humidity Mode is",
                        "If the humidity mode on NAME is PARAM:0", "IF_HUMIDITY_MODE")
                        .addParam("MODE", "LIST", "STRING", modes).toJSON());
                }
            }
            if (setup.can_dehumidify || setup.can_humidify) {
                var states = ph.buildValueIdListFromCSV(setup.humidity_states);
                conditionals.push(new ph.Conditional("Humidity State is",
                    "If the humidity state on NAME is PARAM:0", "IF_HUMIDITY_STATE")
                    .addParam("STATE", "LIST", "STRING", states).toJSON());

                if (setup.can_humidify) {
                    conditionals.push(new ph.Conditional("Humidify setpoint is",
                        "If the Humidify Setpoint on NAME is PARAM:0 To PARAM:1%",
                        "IF_HUMIDIFY_SETPOINT")
                        .addComparisonConditional()
                        .addParamRanged("SETPOINT", 0, 100, "INTEGER", 1).toJSON());
                }

                if (setup.can_dehumidify) {
                    conditionals.push(new ph.Conditional("Dehumidify setpoint is",
                        "If the Dehumidify Setpoint on NAME is PARAM:0 To PARAM:1%",
                        "IF_DEHUMIDIFY_SETPOINT")
                        .addComparisonConditional()
                        .addParamRanged("SETPOINT", 0, 100, "INTEGER", 1).toJSON());
                }

                if (setup.has_outdoor_temperature) {
                    var outdoor_resolution = state.scale[0] == "F" ? setup.outdoor_temperature_resolution_f : setup.outdoor_temperature_resolution_c;
                    var outdoor_temperature_min = -40;
                    var outdoor_temperature_max = state.scale[0] == "F" ? 120 : 50;

                    conditionals.push(new ph.Conditional("Outdoor Temperature is",
                        "If Outdoor Temperature on NAME is PARAM:0 To PARAM:1" + state.scale[0],
                        "IF_OUTDOOR_TEMPERATURE:" + state.scale[0])
                        .addComparisonConditional()
                        .addParamRanged("TEMPERATURE", outdoor_temperature_min, outdoor_temperature_max, "FLOAT", outdoor_resolution).toJSON());
                }
            }



            if (setup.preset_names && setup.preset_names.length > 0) {
                var presets = ph.buildValueIdListFromCSV(setup.hvac_states);
                conditionals.push(new ph.Conditional("Preset is",
                    "If the Preset on NAME is PARAM:0", "IF_PRESET")
                    .addParam("PRESET", "LIST", "STRING", presets).toJSON());
            }

            return Promise.resolve(conditionals);
        })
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

