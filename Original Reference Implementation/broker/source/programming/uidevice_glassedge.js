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
        trimResponse(deviceId, "GET_SETUP", "uidevice_glassedge_setup"),
        trimResponse(deviceId, "GET_STATE", "uidevice_glassedge_state"),
    ];

    return Promise.all(promises)
}

    /*
    screensaver modes appear to be hardcoded.  -- why arent' these in the c4i?
    
                cb_ScreensaverModes.Items.Clear();
68            cb_ScreensaverModes.Items.Add(new ScreensaverModeInfo("None", "none"));
69            cb_ScreensaverModes.Items.Add(new ScreensaverModeInfo("Blank", "blank"));
70            cb_ScreensaverModes.Items.Add(new ScreensaverModeInfo("Date and Time", "dateandtime"));
71            cb_ScreensaverModes.Items.Add(new ScreensaverModeInfo("Current Media", "media"));
72            cb_ScreensaverModes.Items.Add(new ScreensaverModeInfo("Photos", "photos"));
73            cb_ScreensaverModes.Items.Add(new ScreensaverModeInfo("Custom", "custom"));
74            cb_ScreensaverModes.SelectedIndex = 0;
75
    */

var screensaverList=[
    {name:"None",value:"none"},
    {name:"Blank",value:"blank"},
    {name:"Date and Time",value:"dateandtime"},
    {name:"Current Media",value:"media"},
    {name:"Photos",value:"photos"},
    {name:"Custom",value:"custom"},
];

var screensaverDelays=[
    {"name":"after 15 seconds", "value": "15"},
    {"name":"after 30 seconds", "value": "30"},
    {"name":"after 45 seconds", "value": "45"},
    {"name":"after 1 minute", "value": "60"},
    {"name":"after 2 minutes", "value": "120"},
    {"name":"after 3 minutes", "value": "180"},
    {"name":"after 5 minutes", "value": "300"},
    {"name":"after 10 minutes", "value": "600"},
    {"name":"after 15 minutes", "value": "900"},
    {"name":"after 20 minutes", "value": "1200"},
    {"name":"after 25 minutes", "value": "1500"},
    {"name":"after 30 minutes", "value": "1800"},
    {"name":"after 45 minutes", "value": "2700"},
    {"name":"after 1 hour", "value": "3600"}
];

//commands
exports.getCommands=function(deviceId) {
    var commands=[];
    
    var item=director.ItemTableIndexedByDevice[deviceId];
    if(!item) return(Promise.resolve(commands));

    commands.push({label: "Screensaver Mode", display:"Set the screensaver mode on NAME to PARAM:0", 
        command: "SET_SCREENSAVER_MODE", 
        params:[{name: "MODE", type:"LIST", 
        values: screensaverList, valueField:"value", valueDisplay:"{name}", valueType:"STRING"}]
    });

    commands.push({label: "Screensaver Delay", display:"Start the screensaver on NAME PARAM:0", 
        command: "SET_SCREENSAVER_START_TIME", 
        params:[{name: "TIME", type:"LIST", 
        values: screensaverDelays, valueField:"value", valueDisplay:"{name}", valueType:"STRING"}]
    });

    commands.push({label: "Activate Screensaver", display:"Activate the screensaver on NAME", command: "SCREENSAVER_ENTER"});

    commands.push({label: "Dismiss Screensaver", display:"Dismiss the screensaver on NAME", command: "SCREENSAVER_EXIT"});

/*    return statusQueue.enqueue(deviceId)        
    .spread(function (setup,state) { */

        /*
{"evtName":"OnCodeItemAdded","idcodeitem":1,"iddevice":227,"idevent":5001,"idparent":0,"idbefore":0,"type":1,"iddevcmdcond":226,"displayname":"Enable Autobrightness mode on NAME","commandconditional":{"devicecommand":{"owneridtype":"","owneriditem":-1,"command":"SET_AUTOBRIGHTNESS_ENABLED","params":{"param":[{"name":"IS_ENABLED","value":{"type":"STRING","static":true}}]}}},"idcreator":0}
{"evtName":"OnCodeItemAdded","idcodeitem":1,"iddevice":227,"idevent":5001,"idparent":0,"idbefore":0,"type":1,"iddevcmdcond":226,"displayname":"Disable Autobrightness mode on NAME","commandconditional":{"devicecommand":{"owneridtype":"","owneriditem":-1,"command":"SET_AUTOBRIGHTNESS_ENABLED","params":{"param":[{"name":"IS_ENABLED","value":{"type":"STRING","static":false}}]}}},"idcreator":0}

{"evtName":"OnCodeItemAdded","idcodeitem":2,"iddevice":227,"idevent":5001,"idparent":0,"idbefore":0,"type":1,"iddevcmdcond":226,"displayname":"Enable the Proximity Sensor on NAME","commandconditional":{"devicecommand":{"owneridtype":"","owneriditem":-1,"command":"SET_PROXIMITY_SENSOR_ENABLED","params":{"param":[{"name":"IS_ENABLED","value":{"type":"STRING","static":true}}]}}},"idcreator":0}

{"evtName":"OnCodeItemAdded","idcodeitem":3,"iddevice":227,"idevent":5001,"idparent":0,"idbefore":0,"type":1,"iddevcmdcond":226,"displayname":"Enable Alexa on NAME","commandconditional":{"devicecommand":{"owneridtype":"","owneriditem":-1,"command":"SET_ALEXA_ENABLED","params":{"param":[{"name":"IS_ENABLED","value":{"type":"STRING","static":true}}]}}},"idcreator":0}

        */
       commands.push({label: "Enable Auto Brightness", display:"Enable AutoBrightness mode on NAME", command: "SET_AUTOBRIGHTNESS_ENABLED:True"});
       commands.push({label: "Disable Auto Brightness", display:"Disable AutoBrightness mode on NAME", command: "SET_AUTOBRIGHTNESS_ENABLED:False"});

       commands.push({label: "Enable Proximity Sensor", display:"Enable the Proximity Sensor on NAME", command: "SET_PROXIMITY_SENSOR_ENABLED:True"});
       commands.push({label: "Disable Proximity Sensor", display:"Disable the Proximity Sensor on NAME", command: "SET_PROXIMITY_SENSOR_ENABLED:False"});

       commands.push({label: "Enable Alexa", display:"Enable Alexa on NAME", command: "SET_ALEXA_ENABLED:True"});
       commands.push({label: "Disable Alexa", display:"Disable Alexa on NAME", command: "SET_ALEXA_ENABLED:False"});

        return Promise.resolve(commands); 
//    })
}

//conditionals
exports.getConditionals=function(deviceId) {
    var conditionals=[];

    conditionals.push(new ph.Conditional("Proximity Sensor is Enabled","If Proximity Sensor is enabled on NAME","PROXIMITY_SENSOR_IS_ENABLED","RADIO").toJSON())

    conditionals.push(new ph.Conditional("Proximity Sensor is Disabled","If Proximity Sensor is disabled on NAME","PROXIMITY_SENSOR_IS_DISABLED","RADIO").toJSON())

    conditionals.push(new ph.Conditional("Alexa is Enabled","If Alexa is enabled on NAME","ALEXA_IS_ENABLED","RADIO").toJSON())

    conditionals.push(new ph.Conditional("Alexa is Disabled","If Alexa is disabled on NAME","ALEXA_IS_DISABLED","RADIO").toJSON())

    return Promise.resolve(conditionals);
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

//events
exports.getEvents=function(deviceId, eventId) {
    
    var events=[];

    var item=director.ItemTableIndexedByDevice[deviceId];
    
    if(!item) return(Promise.resolve(events));
       
    return Promise.resolve(events);

}

//handle the special blinds level target commands.
exports.buildCommandConditional = function (cond) {
    var name;
    if(cond.conditional) name = cond.conditional;
    else name=cond.command;

    //special programming commands for glassedge
    var xml="";
    var nameParts=name.split(/:/);
    if(nameParts.length==2) {
        name=nameParts[0];
        var value=nameParts[1];

        cond.params=[{"name":"IS_ENABLED", "type": "STRING", "value": value }];

        ph.formatCmdCondDisplay(cond); //replace PARAM:0 w/ args.

//        cond.params["type"]={"type": "STRING", "value": category };

        if(cond.conditional) cond.conditional = name;
        else cond.command=name;

    }   
}