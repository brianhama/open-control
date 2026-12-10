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
exports.getCommands=function() {
    var commands=[];
    
/*
{"evtName":"OnCodeItemAdded","commandconditional":{"devicecommand":{"owneridtype":"","owneriditem":-1,"command":"BEEP","params":{"param":[{"name":"TIME","value":{"type":"INTEGER","static":255}}]}}},"displayname":"Activate the beep until button pressed on System Remote Control SR260","idbefore":0,"idcodeitem":1,"iddevcmdcond":71,"iddevice":362,"idevent":1,"idparent":0,"type":1}

{"evtName":"OnCodeItemAdded","commandconditional":{"devicecommand":{"owneridtype":"","owneriditem":-1,"command":"BEEP","params":{"param":[{"name":"TIME","value":{"type":"INTEGER","static":0}}]}}},"displayname":"Stop the beep on System Remote Control SR260","idbefore":0,"idcodeitem":1,"iddevcmdcond":71,"iddevice":362,"idevent":1,"idparent":0,"type":1}
*/
    commands.push({label:"Beep until button press",display:"Activate the beep until button pressed on NAME", 
        command: "BEEP:UNTILBUTTON"});

    commands.push({label:"Beep for a time",display:"Activate the beep on the NAME for PARAM:0 seconds", 
        command: "BEEP:TIME", params: [{ name: "TIME", type: "RANGE", low:1, high:254, valueType:"INTEGER"}]
    });

    commands.push({label:"Stop beep",display:"Stop the beep on NAME", 
        command: "BEEP:STOP"});

    return Promise.resolve(commands); 
}

//conditionals
exports.getConditionals=function() {
    var conditionals=[];
    
    return Promise.resolve(conditionals);
}

function getScenes(deviceId) {
//    var item=getItem();
    return director.sendDeviceCommandPromise(deviceId,"GET_SCENE_LIST", {})
    .then(function(result) {
        var scenelist=rh.parser.toJson(result,{sanitize:false, object:true, coerce:true}).c4soap.scene_list;
        if(scenelist && scenelist.scene_info) scenelist=scenelist.scene_info;
        if(!scenelist) scenelist=[];
        if(!Array.isArray(scenelist)) scenelist=[scenelist];
        return Promise.resolve(scenelist);
    })
}

//events
exports.getEvents=function(deviceId, eventId) {
    
    var events=[];

    /*

    52    // these must match the enum in the C# driver.cs file.
53    Event_LowBattery25 = 150,
54    Event_LowBattery20,
55    Event_LowBattery15,
56    Event_LowBattery10,
57    Event_LowBattery5, 

*/
    events.push({name:"Battery Level", kind:"RADIO", eventId:150, display:"When NAME is below 25%"});
    events.push({name:"Battery Level", kind:"RADIO", eventId:151, display:"When NAME is below 20%"});
    events.push({name:"Battery Level", kind:"RADIO", eventId:152, display:"When NAME is below 15%"});
    events.push({name:"Battery Level", kind:"RADIO", eventId:153, display:"When NAME is below 10%"});
    events.push({name:"Battery Level", kind:"RADIO", eventId:154, display:"When NAME is below 5%"});

    return Promise.resolve(events);
}

//handle the special beep length specifiers in remote commands.
exports.buildCommandConditional = function (cond) {
    var name;
    if(cond.conditional) name = cond.conditional;
    else name=cond.command;

    //special programming commands for remotes  "BEEP:STOP", "BEEP:UNTILBUTTON"  regular "BEEP" is handled via the usual path.
    var xml="";
    var nameParts=name.split(/:/);
    if(nameParts.length==2) {
        name=nameParts[0];
        var category=nameParts[1];

        if(name=="BEEP" && category=="STOP")
            cond.params=[{"name":"TIME","type": "INTEGER", "value": 0 }];

        if(name=="BEEP" && category=="UNTILBUTTON")
            cond.params=[{"name":"TIME","type": "INTEGER", "value": 255 }];
        
        ph.formatCmdCondDisplay(cond); //replace PARAM:0 w/ args.

//        cond.params["type"]={"type": "STRING", "value": category };

        if(cond.conditional) cond.conditional = name;
        else cond.command=name;

    }
}