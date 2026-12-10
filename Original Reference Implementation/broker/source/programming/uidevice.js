var _=require("lodash");
var Promise=require("bluebird");
var rh=require.main.require("./routeHelper.js");
var ph=require.main.require("./programmingHelper.js");

var director=null;
var initialized=false;

var dsdc=null;

exports.init=function(pDirector) {
    if(initialized) return;  //ignore init if already loaded and initialized.
    director=pDirector;
    if(!dsdc) dsdc=director.sendDeviceCommandPromise;
}

//commands
exports.getCommands=function(deviceId) {
    var commands=[];
    
    var item=director.ItemTableIndexedByDevice[deviceId];
    
    if(!item) return(Promise.resolve(commands));
    
    commands.push({label: "Set the backlight level", id:2 , display:"Set the backlight brightness level on NAME to PARAM:0", command: "BRIGHTNESS", 
        params:[
            { name: "LEVEL", type: "RANGE", low:0, high:100, valueType:"INTEGER"}
        ],
    });

    commands.push({label: "Hide Popup", display:"Hide the current popup message on NAME", command: "HIDE_POPUP"});

    commands.push({label: "Show Popup", id:2 , display:"Show popup message \"PARAM:0\" on NAME", command: "SHOW_POPUP", 
        params:[
            { name: "MESSAGE", type: "STRING" },
            { name: "SHOWOK", type: "LIST", values: [{ "display": "True", "value": "true" }, { "display": "False", "value": "false" }], valueField: "value", valueDisplay: "{display}", valueType: "STRING" },
            { name: "SIZE", value:100, type: "HIDDEN", valueType:"INTEGER" },
            { name: "DELAY", type: "RANGE", low:0, high:100, valueType:"INTEGER"},
            { name: "IMGURL", type: "STRING" },
            { name: "VAR_VARIABLE_ID", value:0, type: "HIDDEN", valueType:"INTEGER" },
            { name: "VAR_DEVICE_ID", value:0, type: "HIDDEN", valueType:"INTEGER" },
        ]
    });

    commands.push({label: "Status Message", id:2 , display:"Show status message \"PARAM:0\" on NAME", command: "SET_STATUS", 
        params:[
            { name: "MESSAGE", type: "STRING" },
            { name: "DELAY", type: "RANGE", low:0, high:100, valueType:"INTEGER"},
            { name: "VAR_VARIABLE_ID", value:0, type: "HIDDEN", valueType:"INTEGER" },
            { name: "VAR_DEVICE_ID", value:0, type: "HIDDEN", valueType:"INTEGER" },
        ]
    });

    return Promise.resolve(commands); 
}

//The get_setup / get_state calls are called for when you query commands, conditionals and events.  
//We cache them for a short time so this doesn't flog director unnecessarily.
function trimResponse(deviceId, command, tag) {
    return director.sendDeviceCommandPromise(deviceId, command, {})
        .then(function (results) {
            var out = rh.trimResponseXMLArray(results, tag);
            return out;
        })
}

var queueAndThrottle = require('../queueAndThrottle.js');
var statusQueue = queueAndThrottle.cacheWithArgs({
	cachedFunction: getStatusState,
	cacheName:"getStatusState",
	cacheTimeout:2500});

function getStatusState(deviceId) {
    var promises = [
        trimResponse(deviceId, "GET_SETUP", "display_device_setup"),
        trimResponse(deviceId, "GET_STATE", "uidevice_state"),
    ];

    return Promise.all(promises)
}

function getSensorList(setup,state) {
    var sensorList=[];
    
    var setupSensorList=setup.all_sensors;
    if(setupSensorList && setupSensorList.sensors && setupSensorList.sensors.sensor) {
        if(!Array.isArray(setupSensorList.sensors.sensor)) setupSensorList.sensors.sensor=[setupSensorList.sensors.sensor];
        for(var i=0;i<setupSensorList.sensors.sensor.length;i++) {
            var sensor=setupSensorList.sensors.sensor[i];
            sensorList.push({name:sensor.SensorName,id:sensor.SensorID, StartEventID: sensor.StartEventID, EndEventID:sensor.EndEventID});
        }
    }

    return sensorList;
}

//conditionals
exports.getConditionals=function(deviceId) {
    
    var conditionals=[];
    var item=director.ItemTableIndexedByDevice[deviceId];
    if(!item) return(Promise.resolve(conditionals));
    var capabilities=item.capabilities||{};

    return statusQueue.enqueue(deviceId)        
    .spread(function (setup,state) {

        var sensorList=getSensorList(setup,state)
    
        if(capabilities.has_backlight || typeof(capabilities.has_backlight)=="undefined") { //apparently this defaults to true in the base driver.
            if(capabilities.has_auto_brightness) {
    
                conditionals.push(new ph.Conditional("Current Brightness is",
                    "If the Brightness NAME level is PARAM:0 PARAM:1", 
                    "BRIGHTNESS")
                    .addComparisonConditionalSansEqual()
                    .addParamRanged("BRIGHT_VAL", 0, 100,"INTEGER").toJSON());
    
    
                conditionals.push(new ph.Conditional("Auto-brightness is Enabled","If Auto-brightness is enabled on NAME","AUTO_BRIGHTNESS_IS_ENABLED","RADIO").toJSON())
    
                conditionals.push(new ph.Conditional("Auto-brightness is Disabled","If Auto-brightness is disabled on NAME","AUTO_BRIGHTNESS_IS_DISABLED","RADIO").toJSON())
    
            }
    
        }
    
        /*{"evtName":"OnCodeItemAdded","idcodeitem":1,"iddevice":1,"idevent":1,"idparent":0,"idbefore":0,"type":2,"iddevcmdcond":227,"displayname":"If Proximity Sensor is sensing on NAME","commandconditional":{"deviceconditional":{"owneridtype":"","owneriditem":-1,"name":"SENSOR_SENSING","params":{"param":[{"name":"SENSOR_ID","value":{"type":"STRING","static":1}}]}}},"idcreator":0}
        
        {"evtName":"OnCodeItemAdded","idcodeitem":3,"iddevice":227,"idevent":5001,"idparent":0,"idbefore":0,"type":2,"iddevcmdcond":227,"displayname":"If Proximity Sensor is NOT sensing on NAME","commandconditional":{"deviceconditional":{"owneridtype":"","owneriditem":-1,"name":"SENSOR_NOT_SENSING","params":{"param":[{"name":"SENSOR_ID","value":{"type":"STRING","static":1}}]}}},"idcreator":0}*/
        
    
        if(sensorList.length>0) {
            var cond=new ph.Conditional("Sensor is Sensing", "If PARAM:0 is sensing on NAME", "SENSOR_SENSING","RADIO").toJSON();
            cond.params=[];
            cond.params.push({ name: "SENSOR_ID", type: "LIST", valueType:"STRING", valueField:"id", valueDisplay:"{name}",
                values:sensorList
            })
            conditionals.push(cond);

            cond=new ph.Conditional("Sensor is not Sensing", "If PARAM:0 is NOT sensing on NAME", "SENSOR_NOT_SENSING","RADIO").toJSON();
            cond.params=[];
            cond.params.push({ name: "SENSOR_ID", type: "LIST", valueType:"STRING", valueField:"id", valueDisplay:"{name}",
                values:sensorList
            })
            conditionals.push(cond);
        }    

        /*
        {"evtName":"OnCodeItemAdded","idcodeitem":1,"iddevice":227,"idevent":5001,"idparent":0,"idbefore":0,"type":2,"iddevcmdcond":226,"displayname":"If Alexa is enabled on NAME","commandconditional":{"deviceconditional":{"owneridtype":"","owneriditem":-1,"name":"ALEXA_IS_ENABLED"}},"idcreator":0}
*/

        if(capabilities.has_alexa==true) {
            conditionals.push(new ph.Conditional("Alexa is Enabled","If Alexa is enabled on NAME","ALEXA_IS_ENABLED","RADIO").toJSON())

            conditionals.push(new ph.Conditional("Alexa is Disabled","If Alexa is disabled on NAME","ALEXA_IS_DISABLED","RADIO").toJSON())
        }
    
        return Promise.resolve(conditionals);
        
    })
}

//loops
exports.getLoops=function(deviceId) {
    return exports.getConditionals(deviceId)
    .then(function(conditionals) {
        _.each(conditionals,function(conditional){
            conditional.display=conditional.display.replace(/^If/,"While");
        })
        return conditionals;
    })}

    /*
 {"evtName":"OnCodeItemAdded","idcodeitem":1,"iddevice":227,"idevent":1,"idparent":0,"idbefore":0,"type":1,"iddevcmdcond":10,"displayname":"Turn off NAME","commandconditional":{"devicecommand":{"command":"ROOM_OFF"}},"idcreator":0}

    */
//events
exports.getEvents=function(deviceId, eventId) {
    
    var events=[];

    var item=director.ItemTableIndexedByDevice[deviceId];    
    if(!item) return(Promise.resolve(events));
    var capabilities=item.capabilities||{};

    return statusQueue.enqueue(deviceId)        
    .spread(function (setup,state) {

        var sensorList=getSensorList(setup,state)
    
        if(capabilities.has_backlight || typeof(capabilities.has_backlight)=="undefined") { //apparently this defaults to true in the base driver.
            events.push({kind:"RADIO", eventId:1, name:"Brightness Changed", display:"When the brightness changes on NAME"});
            events.push({kind:"RADIO", eventId:1, name:"Auto Brightness Enabled", display:"When  Auto-brightness is enabled on NAME"});
            events.push({kind:"RADIO", eventId:1, name:"Auto Brightness Disabled", display:"When  Auto-brightness is disabled on NAME"});
        }

        if(sensorList.length>0) {
            for(var i=0;i<sensorList.length;i++) {
                var sensor=sensorList[i];
                events.push({
                    display: "When " + sensor.name + " Starts Sensing on NAME",
                    kind: "RADIO",
                    eventId: sensor.StartEventID
                });

                events.push({
                    display: "When " + sensor.name + " Stops Sensing on NAME",
                    kind: "RADIO",
                    eventId: sensor.EndEventID
                });
            }
        }
        
        return Promise.resolve(events);

    })
}
