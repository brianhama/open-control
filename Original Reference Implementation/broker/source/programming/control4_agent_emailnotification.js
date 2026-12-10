/*
Broker email notification agent programming

Copyright 2020 Wirepath Home Systems, LLC. All rights reserved.
*/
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


function getTemplateList(deviceId) {
    return director.sendDeviceCommandPromise(deviceId,"GET_TEMPLATE_LIST", {})
    .then(function(result) {
        var jsonResult=rh.parser.toJson(result,{sanitize:false, object:true, coerce:true});
            jsonResult=rh.getDerefValue("c4soap.templates.template",jsonResult,true);

        var list=[];
        for (var i in jsonResult) {
            var bi = jsonResult[i];
            list.push({ name: bi.name, id: bi.templateid });
        }

        return list;
    })			
}


//commands
exports.getCommands=function(deviceId) {
    var commands=[];

    return Promise.all([
        getTemplateList(deviceId)
    ])
	.then(function(templatelist) {
        //send a template notification
/*        commands.push({label:"Send Email Notification by Template XML",id:0, display:"Send Email Notification \"PARAM:0\"", 
            command: "SEND_NOTIFICATION", params: [
                {name:"EMAIL_XML", type:"STRING", values:results[3], valueField:"xml",valueDisplay:"{name}", valueType:"STRING"}
            ]
        });
*/
/*        commands.push({label:"Get Template List",id:0, display:"Get Email Notification Template List", 
            command: "GET_TEMPLATE_LIST", params: [] });
*/            
        //send a dynamic email notification
        var params=[
            {name:"to", type: "STRING" },
            {name:"subject", type: "STRING" },
            {name:"message", type: "STRING" },
            {name:"timestamp", type:"LIST", valueField:"value", valueDisplay:"{display}", valueType:"INTEGER", values: [{"display":"Yes","value":1},{"display":"No","value":0}], default: 1}
        ];

        commands.push({label:"Email Notification",id:0,display:"Email Notification to 'PARAM:0' with subject as: 'PARAM:1'",
            command: "SEND_EMAIL", params: params
        });

        commands.push({label:"Add Email Notification Template",id:1,display:"Add email notification template", 
            command: "ADD_TEMPLATE", params: [ {name:"TEMPLATE_XML", type: "STRING" }]
        });

        commands.push({label:"Delete Email Notification Template",id:2,display:"Delete email notification template", 
            command: "DELETE_TEMPLATE", params: [ {name:"TEMPLATE_XML", type: "STRING" }]
        });

        commands.push({label:"Modify Email Notification Template",id:3,display:"Modify email notification template", 
            command: "MODIFY_TEMPLATE", params: [ 
                {name:"TEMPLATE_ID", type:"LIST", values:templatelist, valueField:"id",valueDisplay:"{name}", valueType:"INTEGER"},
                {name:"TEMPLATE_XML", type: "STRING" }]
        });
        
        commands.push({label:"Get Email Notification Template",id:4,display:"Get email notification template", 
            command: "GET_TEMPLATE", params: [
                {name:"TEMPLATE_ID", type:"LIST", values:templatelist, valueField:"id",valueDisplay:"{name}", valueType:"INTEGER"}
            ]
        });

        commands.push({label:"Get Email Notification Template List",id:5,display:"Get email notification template list", 
            command: "GET_TEMPLATE_LIST", params: []
        });
        
        return commands;

    });
}

//conditionals
exports.getConditionals=function() {
    var conditionals=[];

    return Promise.resolve(conditionals);
}

//some conditionals require broker to convert values to degC * 10
//handle those here; forward the rest back to programmingHelper / sendItemCmdReq
exports.buildCommandConditional = function (cond) {
    var name;
    if(cond.conditional) name = cond.conditional;
    else name=cond.command;

    ph.formatCmdCondDisplay(cond); //replace PARAM:0 w/ args.
            
    if(name=="SEND_EMAIL") {
        cond.command="SEND_EMAIL";
        //convert json to xml...

        //if somebody really wants to supply the raw xml...
        if(ph.getParam(cond.params,"EMAIL_XML"))
            return;

        var to=ph.getParam(cond.params,"to")||{};
        if(typeof(to.value)=="undefined") { 
            throw new Error("Must include 'to' in parameters object")
        }
        var subject=ph.getParam(cond.params,"subject")||{};
        var message=ph.getParam(cond.params,"message")||{};
        var timestamp=ph.getParam(cond.params,"timestamp")||{};

        var templateXML='<template><templateid>0</templateid><name/><email>'
			+'<to>'+ (to.value||"") + '</to>'
			+'<subject>'+ (subject.value||"") + '</subject>'
			+'<body>'+ (message.value||"") + '</body>'
			+'<timestamp>'+ (timestamp.value||"") + '</timestamp>'
			+'</email></template>'
        
        cond.params=[
            {name:"SUBJECT", value:(subject.value||""), type:"STRING"},
            {name:"EMAIL_XML", value:templateXML, type:"XML"},
            {name:"TO", value:(to.value||""), type:"STRING"}
            ];
    }
}
