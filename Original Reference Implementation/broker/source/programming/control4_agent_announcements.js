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
    
    commands.push({label:"Execute Announcement",display:"Execute Announcement 'PARAM:0'", 
        command: "execute_announcement", params: [
            {name:"id",type:"LIST", valueType:"INTEGER", 
            "valueSrc": { "method": "GET", "path": "/api/v1/agents/announcements"}, valueField:"id", valueDisplay:"{name}"
        }]
    });

    return Promise.resolve(commands); 
}

//conditionals
exports.getConditionals=function() {
    var conditionals=[];
    
    return Promise.resolve(conditionals);
}

function getAnnouncements(deviceId) {

    return director.sendDeviceCommandPromise(deviceId,"get_announcements", {})
    .then(function(result){
        var announcementsList=rh.parser.toJson(result,{sanitize:false, object:true, coerce:true}).c4soap.announcements;
        if(announcementsList && announcementsList.announcement) announcementsList=announcementsList.announcement;
        if(!announcementsList) announcementsList=[];
        if(!Array.isArray(announcementsList)) announcementsList=[announcementsList];
        return Promise.resolve(announcementsList);
    })
}


//events
exports.getEvents=function(deviceId, eventId) {
    
    var events=[];
        
    return getAnnouncements(deviceId)
    .each(function(announcement,i) {
        events.push({name:"When announcement '" + announcement.name + "' executes", kind:"RADIO", 
            eventId: announcement.id, display:"Announcement '" + announcement.name + "' executed."});
        events.push({name:"When announcement '" + announcement.name + "' completes", kind:"RADIO", 
            eventId: announcement.id + 50000, display:"Announcement '" + announcement.name + "' completed."});
    })
    .then(function(){
        if(events.length>0) {
            events.push({name:"When Any Announcement executes", kind:"RADIO", 
                eventId: 0, display:"Any announcement executed."});
            events.push({name:"When Any Announcement completes", kind:"RADIO", 
                eventId: 50000, display:"Any announcement completed."});
        }
        return events;
    });

}