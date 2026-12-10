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


function getLuaCommands(item) {
    
    var commands;
    if(item.config && item.config.commands && item.config.commands.command)
        commands=item.config.commands.command;
    else
        return [];

    if(!Array.isArray(commands)) commands=[commands];
    var out=[];
    
    _.each(commands,function(command) {
        var cmd={};
        cmd.command=command.name;
        cmd.label=command.name;
        
        //https://jira.control4.com/browse/DT-869 also - we should not crater hard if something dies in a broker cache parser.
        if(!command.description) {
            command.description=command.name;
        }

        cmd.display=command.description.replace(/(PARAM)(\d)/g,function(match,paramstr,paramnum) {
            return paramstr + ":" + (Number(paramnum) - 1); //make it zero referenced.
        });

        var params;
        if(command.params && command.params.param) {
            params=command.params.param;
            if(!Array.isArray(params)) params=[params];
            _.each(params,function(param) {
                if(param.items && param.items.item) {
                    param.items=param.items.item;
                    if(!Array.isArray(param.items)) param.items=[param.items];
                }
            })
            
        }
        if(params)
            cmd.params=params;
        out.push(cmd);
    })
    
    return out;
}


function getLuaEvents(item) {
    var events;

    return director.sendDeviceCommandPromise(item.id,"GET_EVENTS",{})
    .then(function(results) {
        var out=[];

        var luaevents=rh.trimResponseXMLArray(results,"events");

        if(luaevents && luaevents.event) { 
            luaevents=luaevents.event;
            if(!Array.isArray(luaevents)) luaevents=[luaevents];
            _.each(luaevents,function(event) {
                var evt={};
                evt.kind="RADIO";
                evt.name=event.name;
                evt.display=event.description;
                evt.eventId=event.id;
                evt.deviceId=item.id;
                
                out.push(evt);
            })
        }

        if(item.config && item.config.events && item.config.events.event)
            events=item.config.events.event;
        else if(item.events && item.events.event)
            events=item.events.event;
        else if(item.events && Array.isArray(item.events) && typeof(item.events[0].event)!="undefined" )
            events=item.events[0].event;
        else if(item.events && Array.isArray(item.events) && item.events[0]!="" ) //https://jira.control4.com/browse/CS-8182
            events=item.events;
        else
            events=[];

        //events from the driver.xml
        if(!Array.isArray(events)) events=[events];
        
        _.each(events,function(event) {
            var evt={};
    //        evt.type="lua_gen";
            evt.name=event.name;
            evt.kind="RADIO";
            if(event.description && event.description.indexOf("NAME")==-1)
                evt.display="NAME - " + event.description;
            else
                evt.display=event.description;
            evt.eventId=event.id;
            evt.deviceId=item.id;
            var params;
            if(event.params && event.params.param) {
                params=event.params.param;
                if(!Array.isArray(params)) params=[params];
                _.each(params,function(param) {
                    if(param.items && param.items.item) {
                        param.items=param.items.item;
                        if(!Array.isArray(param.items)) param.items=[param.items];
                    }
                })
                
            }
            if(params)
                evt.params=params;
            out.push(evt);
        })
        
        //logger.silly("Got new Lua events", out);
        return out;
        
    })
}

//commands
exports.getCommands=function(deviceId) {
    var commands=[];
    
    var item=director.ItemTableIndexedByDevice[deviceId];    
    if(!item) return(Promise.resolve(commands));
    
    return Promise.resolve(getLuaCommands(item));    
}

//conditionals
exports.getConditionals=function(deviceId) {
    var conditionals=[];
    
    return Promise.resolve(conditionals);
    
    //ph.getDeviceVariableConditionals(deviceId)
}

//loops
exports.getLoops=function(deviceId) {
    return exports.getConditionals(deviceId);
}

//events
exports.getEvents=function(deviceId, eventId) {
    var events=[];
    
    var item=director.ItemTableIndexedByDevice[deviceId];    
    if(!item) return(Promise.resolve(events));
    return getLuaEvents(item);    
}
