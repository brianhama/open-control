var ph=require.main.require("./programmingHelper.js");

var director=null;
var initialized=false;

var dsdc=null;

exports.init=function(pDirector) {
    if(initialized) return;  //ignore init if already loaded and initialized.
    director=pDirector;
    if(!dsdc) dsdc=director.sendDeviceCommandPromise;
}
/*
{"evtName":"OnCodeItemAdded","commandconditional":{"devicecommand":{"owneridtype":"","owneriditem":-1,"command":"PRO_RING_DOOR_STATION","params":""}},"displayname":"Ring the doorbell","idbefore":0,"idcodeitem":1,"idcreator":0,"iddevcmdcond":26616,"iddevice":26617,"idevent":1,"idparent":0,"type":1}

*/


//commands
exports.getCommands=function(deviceId) {
    var commands=[];
    
    commands.push({display:"Ring the doorbell", command: "PRO_RING_DOOR_STATION"});
    commands.push({display:"Enable button backlight", command: "PRO_ENABLE_BUTTON_BACKLIGHT"});
    commands.push({display:"Disable button backlight", command: "PRO_DISABLE_BUTTON_BACKLIGHT"});

    return ph.mergeXMLCommands(deviceId,commands);
}

//conditionals
exports.getConditionals=function(deviceId) {
    var conditionals=[];

    return ph.mergeXMLConditionals(deviceId,conditionals)
}

//loops
exports.getLoops=function(deviceId) {
    return exports.getConditionals(deviceId)
    .each(function(conditional) {
        conditional.display=conditional.display.replace(/^If/,"While");
    });
}

/*

            CUSTOMBUTTON1_PRESSED = 19,
428            CUSTOMBUTTON2_PRESSED = 20,
429            CUSTOMBUTTON1_RELEASED = 21,
430            CUSTOMBUTTON2_RELEASED = 22,

released: 0
pressed: 1

*/


//events
exports.getEvents=function(deviceId, eventId) {
    var events=[];

    events.push({kind:"RADIO", eventId:19, display:"When NAME Custom Button 1 is pressed"});
    events.push({kind:"RADIO", eventId:21, display:"When NAME Custom Button 1 is released"});

    events.push({kind:"RADIO", eventId:20, display:"When NAME Custom Button 2 is pressed"});
    events.push({kind:"RADIO", eventId:22, display:"When NAME Custom Button 2 is released"});

    events.push({kind:"RADIO", eventId:0, display:"When NAME door bell is released"});
    events.push({kind:"RADIO", eventId:1, display:"When NAME door bell is pressed"});
    
    return ph.mergeXMLEvents(deviceId,events); 
}
