var _=require("lodash");
var Promise=require("bluebird");
var rh=require.main.require("./routeHelper.js");
var ph=require.main.require("./programmingHelper.js");

var director=null;

var dsdc=null;

exports.init=function(pDirector) {
    director=pDirector;
    if(!dsdc) dsdc=director.sendDeviceCommandPromise;
}

//debug building action cache.
var ERID=2000;
var virtualRoomCommands=
{
    "PIP":{command:"PIP", commandId:153, eventId:ERID+1},
    "Menu":{command:"MENU", commandId:108, eventId:ERID+2},
    "Mute toggle":{command:"MUTE_TOGGLE", commandId:100, eventId:ERID+3},
    "Mute on":{command:"MUTE_ON", commandId:100, eventId:ERID+4},
    "Mute off":{command:"MUTE_OFF", commandId:100, eventId:ERID+5},

    "Volume up (pulse)":{command:"PULSE_VOL_UP", commandId:106, eventId:ERID+6},
    "Volume up (start)":{command:"START_VOL_UP", commandId:106, eventId:ERID+7},
    "Volume up (stop)":{command:"STOP_VOL_UP", commandId:106, eventId:ERID+8},

    "Volume down (pulse)":{command:"PULSE_VOL_DOWN", commandId:107, eventId:ERID+9},
    "Volume down (start)":{command:"START_VOL_DOWN", commandId:107, eventId:ERID+10},
    "Volume down (stop)":{command:"STOP_VOL_DOWN", commandId:107, eventId:ERID+11},

    "Page up (pulse)":{command:"PAGE_UP", commandId:118, eventId:ERID+12},
    "Page up (start)":{command:"START_PAGE_UP", commandId:118, eventId:ERID+13},
    "Page up (stop)":{command:"STOP_PAGE_UP", commandId:118, eventId:ERID+14},

    "Page down (pulse)":{command:"PAGE_DOWN", commandId:119, eventId:ERID+15},
    "Page down (start)":{command:"START_PAGE_DOWN", commandId:119, eventId:ERID+16},
    "Page down (stop)":{command:"STOP_PAGE_DOWN", commandId:119, eventId:ERID+17},

    "Channel up (pulse)":{command:"PULSE_CH_UP", commandId:104, eventId:ERID+18},
    "Channel up (start)":{command:"START_CH_UP", commandId:104, eventId:ERID+19},
    "Channel up (stop)":{command:"STOP_CH_UP", commandId:104, eventId:ERID+20},

    "Channel down (pulse)":{command:"PULSE_CH_DOWN", commandId:105, eventId:ERID+21},
    "Channel down (start)":{command:"START_CH_DOWN", commandId:105, eventId:ERID+22},
    "Channel down (stop)":{command:"STOP_CH_DOWN", commandId:105, eventId:ERID+23},

    "Guide":{command:"GUIDE", commandId:124, eventId:ERID+24},
    "Select":{command:"ENTER", commandId:111, eventId:ERID+25},

    "Navigate up (pulse)":{command:"UP", commandId:113, eventId:ERID+26},
    "Navigate up (start)":{command:"START_UP", commandId:113, eventId:ERID+27},
    "Navigate up (stop)":{command:"STOP_UP", commandId:113, eventId:ERID+28},

    "Navigate down (pulse)":{command:"DOWN", commandId:114, eventId:ERID+29},
    "Navigate down (start)":{command:"START_DOWN", commandId:114, eventId:ERID+30},
    "Navigate down (stop)":{command:"STOP_DOWN", commandId:114, eventId:ERID+31},

    "Navigate right (pulse)":{command:"RIGHT", commandId:116, eventId:ERID+32},
    "Navigate right (start)":{command:"START_RIGHT", commandId:116, eventId:ERID+33},
    "Navigate right (stop)":{command:"STOP_RIGHT", commandId:116, eventId:ERID+34},

    "Navigate left (pulse)":{command:"LEFT", commandId:115, eventId:ERID+35},
    "Navigate left (start)":{command:"START_LEFT", commandId:115, eventId:ERID+36},
    "Navigate left (stop)":{command:"STOP_LEFT", commandId:115, eventId:ERID+37},

    "Recall":{command:"RECALL", commandId:122, eventId:ERID+38},
    "Info":{command:"INFO", commandId:120, eventId:ERID+39},
    "Cancel":{command:"CANCEL", commandId:121, eventId:ERID+40},
    "Back":{command:"BACK", commandId:154, eventId:ERID+41},
    "DVR":{command:"PVR", commandId:123, eventId:ERID+42},
    "Skip back":{command:"SKIP_REV", commandId:5, eventId:ERID+43},
    "Skip forward":{command:"SKIP_FWD", commandId:4, eventId:ERID+44},

    "Rewind (pulse)":{command:"SCAN_REV", commandId:117, eventId:ERID+45},
    "Rewind (start)":{command:"START_SCAN_REV", commandId:117, eventId:ERID+46},
    "Rewind (stop)":{command:"STOP_SCAN_REV", commandId:117, eventId:ERID+47},

    "Forward (pulse)":{command:"SCAN_FWD", commandId:6, eventId:ERID+48},
    "Forward (start)":{command:"START_SCAN_FWD", commandId:6, eventId:ERID+49},
    "Forward (stop)":{command:"STOP_SCAN_FWD", commandId:6, eventId:ERID+50},

    "Pause":{command:"PAUSE", commandId:3, eventId:ERID+51},
    "Stop":{command:"STOP", commandId:2, eventId:ERID+52},
    "Record":{command:"RECORD", commandId:8, eventId:ERID+53},
    "Play":{command:"PLAY", commandId:1, eventId:ERID+54},
    "Open Close":{command:"OPEN_CLOSE", commandId:117, eventId:ERID+55},
    "Eject":{command:"EJECT", commandId:117, eventId:ERID+56},
    "1":{command:"NUMBER_1", commandId:11, eventId:ERID+57},
    "2":{command:"NUMBER_2", commandId:12, eventId:ERID+58},
    "3":{command:"NUMBER_3", commandId:13, eventId:ERID+59},
    "4":{command:"NUMBER_4", commandId:14, eventId:ERID+60},
    "5":{command:"NUMBER_5", commandId:15, eventId:ERID+61},
    "6":{command:"NUMBER_6", commandId:16, eventId:ERID+62},
    "7":{command:"NUMBER_7", commandId:17, eventId:ERID+63},
    "8":{command:"NUMBER_8", commandId:18, eventId:ERID+64},
    "9":{command:"NUMBER_9", commandId:19, eventId:ERID+65},
    "0":{command:"NUMBER_0", commandId:10, eventId:ERID+66},
    "-":{command:"DASH", commandId:22, eventId:ERID+67},
    "*":{command:"STAR", commandId:23, eventId:ERID+68},
    "#":{command:"POUND", commandId:24, eventId:ERID+69},
    "CONTROL4":{command:"CONTROL4", commandId:26, eventId:ERID+71},

    "Red Button":{command:"PROGRAM_A", commandId:0, eventId:ERID+72},
    "Green Button":{command:"PROGRAM_B", commandId:0, eventId:ERID+73},
    "Yellow Button":{command:"PROGRAM_C", commandId:0, eventId:ERID+74},
    "Blue Button":{command:"PROGRAM_D", commandId:0, eventId:ERID+75},

    "Tv Off":{command:"TV_OFF", commandId:0, eventId:ERID+76},
    "Order":{command:"ORDER", commandId:0, eventId:ERID+77},
    "Closed Captioned":{command:"CLOSED_CAPTIONED", commandId:0, eventId:ERID+78},
    "Exit":{command:"EXIT", commandId:0, eventId:ERID+79},
    "Function":{command:"FUNCTION", commandId:0, eventId:ERID+80},
    "Power":{command:"POWER", commandId:0, eventId:ERID+81},

    "Listen Button":{command:"PROGRAM_LISTEN", commandId:0, eventId:ERID+82},
    "Watch Button":{command:"PROGRAM_WATCH", commandId:0, eventId:ERID+83},

    "Custom 1":{command:"CUSTOM_1", commandId:100, eventId:ERID+84},
    "Custom 2":{command:"CUSTOM_2", commandId:100, eventId:ERID+85},
    "Custom 3":{command:"CUSTOM_3", commandId:100, eventId:ERID+86}
};

exports.getCommands=function(roomId) {
    if(typeof(roomId)=="undefined")
        roomId="{deviceId}"

    var commands=[];
    
    commands.push({label:"Turn Off all Audio/Video in Room",display:"Turn Off all Audio/Video in room NAME", command: "ROOM_OFF"});

//{"devicecommand":{"command":"SELECT_VIDEO_MEDIA","params":{"param":[{"name":"deselect","value":{"type":"BOOL","static":1}},{"name":"mediaid","value":{"type":"INT","static":1}},{"name":"type","value":{"type":"STRING","static":"BROADCAST_VIDEO"}}]}}}}
    commands.push({label:"Select Playlist",display:"Select the playlist \"PARAM:0\" in NAME", 
        command: "SELECT_AUDIO_MEDIA:PLAYLIST", params: [
            {name:"mediaid",type:"LIST", valueType:"INTEGER", 
            "valueSrc": { "method": "GET", "path": "/api/v1/locations/rooms/"+roomId+"/media/albums/playlists"}, 
            valueField:"id", valueDisplay:"{title}" },
            { "name": "deselect", "valueType": "BOOL", "value": "1" }]
    });

    commands.push({label:"Select Movie",display:"Select the video \"PARAM:0\" in NAME", 
        command: "SELECT_VIDEO_MEDIA:MOVIE", params: [
            {name:"mediaid",type:"LIST", valueType:"INTEGER", 
            "valueSrc": { "method": "GET", "path": "/api/v1/locations/rooms/"+roomId+"/media/movies"}, 
            valueField:"id", valueDisplay:"{title}" },
            { "name": "deselect", "valueType": "BOOL", "value": "1" }]
    });

    commands.push({label:"Select Movie Audio",display:"Select the video's audio \"PARAM:0\" in NAME", 
        command: "SELECT_AUDIO_MEDIA:MOVIE", params: [
            {name:"mediaid",type:"LIST", valueType:"INTEGER", 
            "valueSrc": { "method": "GET", "path": "/api/v1/locations/rooms/"+roomId+"/media/movies"}, 
            valueField:"id", valueDisplay:"{title}" },
            { "name": "deselect", "valueType": "BOOL", "value": "1" }]
    });

    commands.push({label:"Select Broadcast Audio",display:"Select the channel \"PARAM:0\" in NAME", 
        command: "SELECT_AUDIO_MEDIA:BROADCAST_AUDIO", params: [
            {name:"mediaid",type:"LIST", valueType:"INTEGER", 
            "valueSrc": { "method": "GET", "path": "/api/v1/locations/rooms/"+roomId+"/media/broadcast_audio"}, 
            valueField:"id", valueDisplay:"{name}"},
            { "name": "deselect", "valueType": "BOOL", "value": "1" }]
    });

/*
<devicecommand><command>SELECT_AUDIO_MEDIA</command><params><param><name>deselect</name><value type="BOOL"><static>1</static></value></param><param><name>mediaid</name><value type="INT"><static>24</static></value></param><param><name>type</name><value type="STRING"><static>BROADCAST_AUDIO</static></value></param></params></devicecommand>
*/
    commands.push({label:"Select Broadcast Video",display:"Select the channel \"PARAM:0\" in NAME", 
        command: "SELECT_VIDEO_MEDIA:BROADCAST_VIDEO", params: [
            {name:"mediaid",type:"LIST", valueType:"INTEGER", 
            "valueSrc": { "method": "GET", "path": "/api/v1/locations/rooms/"+roomId+"/media/broadcast_video"}, 
            valueField:"id", valueDisplay:"{name}" },
            { "name": "deselect", "valueType": "BOOL", "value": "1" }]
    });

/*
    commands.push({label:"Select Rhapsody Channel",display:"Select the channel \"PARAM:0\" in NAME", 
        command: "SELECT_RHAPSODY_MEDIA", params: [
            {name:"deviceid",type:"LIST", valueType:"INTEGER", 
            "valueSrc": { "method": "GET", "path": "/api/v1/locations/rooms/"+roomId+"/media/albums"}, 
            valueField:"id", valueDisplay:"{title} - {artist}"
            }]
    });

    commands.push({label:"Select Rhapsody Playlist",display:"Select the playlist \"PARAM:0\" as the audio source in NAME", 
        command: "SELECT_RHAPSODY_MEDIA", params: [
            {name:"deviceid",type:"LIST", valueType:"INTEGER", 
            "valueSrc": { "method": "GET", "path": "/api/v1/locations/rooms/"+roomId+"/media/albums"}, 
            valueField:"id", valueDisplay:"{title} - {artist}"
            }]
    });
    */


//close: need to break out selecting album vs selecting songs by album.
    commands.push({label:"Select Album",display:"Select the PARAM:0 as the audio source in NAME", 
        command: "SELECT_AUDIO_MEDIA:ALBUM", params: [
            {name:"mediaid",type:"LIST", valueType:"INTEGER", 
            "valueSrc": { "method": "GET", "path": "/api/v1/locations/rooms/"+roomId+"/media/albums"}, 
            valueField:"id", valueDisplay:"{title} - {artist}" },
        { "name": "deselect", "valueType": "BOOL", "value": "1" }]
    });

    //{"evtName":"OnCodeItemAdded","idcodeitem":1,"iddevice":10,"idevent":1,"idparent":0,"idbefore":0,"type":1,"iddevcmdcond":10,"displayname":"Select the Insignia NS-LCD19A as the audio source in NAME","commandconditional":{"devicecommand":{"command":"SELECT_AUDIO_DEVICE","params":{"param":[{"name":"deviceid","value":{"type":"INT","static":320}}]}}}}
    commands.push({label:"Select an Audio Device",display:"Select the PARAM:0 as the audio source in NAME", 
        command: "SELECT_AUDIO_DEVICE", params: [
            {name:"deviceid",type:"LIST", valueType:"INTEGER", 
            "valueSrc": { "method": "GET", "path": "/api/v1/locations/rooms/"+roomId+"/audio_devices"}, 
            valueField:"id", valueDisplay:"{name}" },
            { "name": "deselect", "valueType": "BOOL", "value": "1" }]
    }); 
    

    commands.push({label:"Select an Video Device",display:"Select the PARAM:0 as the video source in NAME", 
        command: "SELECT_VIDEO_DEVICE", params: [
            {name:"deviceid",type:"LIST", valueType:"INTEGER", 
            "valueSrc": { "method": "GET", "path": "/api/v1/locations/rooms/"+roomId+"/video_devices"}, valueField:"id", valueDisplay:"{name}"},
            { "name": "deselect", "valueType": "BOOL", "value": "1" }]
    });

    var hasDiscreteVolume= director.VariablesTableIndexed[roomId + ":" + 1016];
    if(typeof(hasDiscreteVolume)!="undefined") hasDiscreteVolume=((hasDiscreteVolume.value)==1);
    if(hasDiscreteVolume) {
        commands.push({label: "Set Volume", display:"Set Volume on the NAME to PARAM:0", command: "SET_VOLUME_LEVEL", 
            params:[{ name: "LEVEL", type: "RANGE", low:0, high:100, valueType:"INTEGER"}],
        });
    }

    var hasDiscreteMute= director.VariablesTableIndexed[roomId + ":" + 1017];
    if(typeof(hasDiscreteMute)!="undefined") hasDiscreteMute=((hasDiscreteMute.value)==1);
    if(hasDiscreteMute) {
        commands.push({label:"Mute On",display:"Mute On in NAME", command: "MUTE_ON"});
        commands.push({label:"Mute Off",display:"Mute Off in NAME", command: "MUTE_OFF"});
    }

    //loop thru array above and add to commands array.
    _.each(virtualRoomCommands,function(cmd,key) {
        commands.push({label: key, display: "Send Command " + key + " to NAME", command: cmd.command});
    })
         
    return Promise.resolve(commands); 
}

exports.buildCommandConditional=function(cond) {
    //given the json params back from the UI, convert to something the CONDITIONAL_XML syntax can deal with.
    var name;
    if(cond.conditional) name = cond.conditional;
    else name=cond.command;
    
    //special media cases...add the type parameter and deseslect parameter
    var xml="";
    var nameParts=name.split(/:/);
    if(nameParts.length==2) {
        name=nameParts[0];
        var category=nameParts[1];
        
        ph.formatCmdCondDisplay(cond); //replace PARAM:0 w/ args.

/*        var deselect=ph.getParam(cond.params,"deselect");
        if(typeof(deselect)=="undefined") {
           cond.params.push( { "name": "deselect", "type": "BOOL", "value": "1" });
        }
        */

        cond.params.push( { "name": "type", "type": "STRING", "value": category });

        if(cond.conditional) cond.conditional = name;
        else cond.command=name;

    }
}

//conditionals
exports.getConditionals=function(roomId) {

    var conditionals=[];
    
    conditionals.push(new ph.Conditional("Room Power State",
        "If Room NAME Power is PARAM:0","PowerState")
        .addParam( "STATE", "LIST", "STRING",[{display:"On",value:"ON"},{display:"Off",value:"OFF"}]).toJSON())

    conditionals.push(new ph.Conditional("Current Volume is",
        "If Room NAME Current Volume is PARAM:0 PARAM:1", "CurrentVol")
        .addComparisonConditional()
        .addParamRanged("SETTING", 0, 100,"INTEGER").toJSON());
       
    conditionals.push(new ph.Conditional("Is Muted",
        "If Room NAME MUTE is PARAM:0", "IsMuted")
        .addParamTrueFalse( "STATE").toJSON());

    conditionals.push(new ph.Conditional("Is In Navigation",
        "If Room NAME In Navigation is PARAM:0", "InNav")
        .addParamTrueFalse( "STATE").toJSON());

    conditionals.push(new ph.Conditional("Using Default Volumes",
        "If Room NAME Using Default Volumes is PARAM:0", "DefaultVol")
        .addParamTrueFalse( "STATE").toJSON());

    conditionals.push(new ph.Conditional("Media Scenes Active",
        "If Room NAME Active Media Scene is PARAM:0", "Linked")
        .addParamTrueFalse( "STATE").toJSON());

//{"evtName":"OnCodeItemAdded","idcodeitem":24,"iddevice":8,"idevent":1,"idparent":0,"idbefore":0,"type":2,"iddevcmdcond":8,"displayname":"If Room NAME Selected Audio Device is Home Controller","commandconditional":
//{"deviceconditional":{"owneridtype":"","owneriditem":-1,"name":"AudioSelection","params":{"param":[{"name":"STATE","value":{"type":"STRING","static":"IS"}},{"name":"DEVICEID","value":{"type":"INTEGER","static":9}}]}}}}

//{"evtName":"OnCodeItemAdded","idcodeitem":25,"iddevice":8,"idevent":1,"idparent":0,"idbefore":0,"type":2,"iddevcmdcond":8,"displayname":"If Room NAME Selected Audio Device is not Home Controller","commandconditional":
//{"deviceconditional":{"owneridtype":"","owneriditem":-1,"name":"AudioSelection","params":{"param":[{"name":"STATE","value":{"type":"STRING","static":"IS NOT"}},{"name":"DEVICEID","value":{"type":"INTEGER","static":9}}]}}}}
    conditionals.push(new ph.Conditional("Audio Device Selected",
        "If Room NAME Selected Audio Device PARAM:0 PARAM:1", "AudioSelection")
        .addParam_IS_ISNOT("STATE")
        .addDynamicParam("DEVICEID","LIST","INTEGER",{ 
            "valueSrc": { "method": "GET", "path": "/api/v1/locations/rooms/"+roomId+"/audio_devices"}, 
            valueField:"id", valueDisplay:"{name}"}
        ).toJSON()); 
    
    conditionals.push(new ph.Conditional("Video Device Selected",
        "If Room NAME Selected Video Device PARAM:0 PARAM:1", "VideoSelection")
        .addParam_IS_ISNOT("STATE")
        .addDynamicParam("DEVICEID","LIST","INTEGER",{ 
            "valueSrc": { "method": "GET", "path": "/api/v1/locations/rooms/"+roomId+"/video_devices"}, 
            valueField:"id", valueDisplay:"{name}"}
        ).toJSON()); 

    return Promise.resolve(conditionals);
}

//same as conditionals except with "While" in front :)
exports.getLoops=function(roomId) {
    return exports.getConditionals(roomId)
    .then(function(conditionals) {
        _.each(conditionals,function(conditional){
            conditional.display=conditional.display.replace(/^If/,"While");
        })
        return conditionals;
    })
}

//events
exports.getEvents=function(roomId) {

    var events=[];
    events.push({name:"Room Off", kind:"RADIO", eventId:1, display:"When the room NAME turns off"});
    events.push({name:"Audio Selection Changed", kind:"RADIO", display:"When the audio selection changes in room NAME", eventId:2});
    events.push({name:"Video Selection Changed", kind:"RADIO", display:"When the video selection changes in room NAME", eventId:3});

    var valSrc=[];
    _.each(virtualRoomCommands,function(cmd,key) {
        valSrc.push({"name":key, "eventId":cmd.eventId});
    })
    
    events.push({name:"Commands", display: "When Command `PARAM:0` is received by NAME", 
        params:[{name: "eventId", type:"LIST", valueField:"eventId", valueDisplay:"{name}", valueType:"INTEGER", values: valSrc}]});

/*    _.each(virtualRoomCommands,function(cmd,key) {
        events.push({name:key, display: "When Command " + key + " is received by NAME", 
            eventId: cmd.eventId, kind:"RADIOGROUP", groupId:0});
    })
    
*/
    events.push({ name:"Custom IR Code",
        display:"When custom IR code `PARAM:0` is received by NAME",
        params:[{ name: "eventId", type: "RANGE", low:200, high:4000, default: 500, evLow:2400, evHigh: 6200, valueType:"INTEGER"}],
        templateToEventId: "2200 + {0}",
        templateFromEventId: "{0} - 2200"});
    
    return Promise.resolve(events);
}


