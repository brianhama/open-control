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

/*

https://confluence.control4.com/display/WS/Push+Notification+Agent+Commands

Send a notification. The notification can be specified in one of three ways: a parameter specifying the template ID, a parameter specifying the XML notification definition, or individual parameters defining the attributes of the notification.

<c4soap name="OnCodeItemAdded" result="0" async="1"><param name="idcodeitem" type="ulong">1</param><param name="iddevice" type="ulong">1</param>
<param name="idevent" type="ulong">1</param><param name="idparent" type="ulong">0</param><param name="idbefore" type="ulong">0</param>
<param name="type" type="ulong">1</param>
<param name="iddevcmdcond" type="ulong">640</param><param name="displayname" type="string">Send Push Notification "This is my left"</param>
<param name="commandconditional" type="xml">
    <devicecommand owneridtype="agent" owneriditem="2"><command>SEND_NOTIFICATION</command>
        <params><param><name>TEMPLATE_ID</name><value type="INTEGER">\x0a<static>2</static></value>\x0a</param>\x0a</params>
    </devicecommand>
</param>
</c4soap>

<devicecommand><command>SEND_NOTIFICATION</command><params><param><name>TEMPLATE_ID</name><value type="INTEGER"><static>2</static></value></param></params></devicecommand>

*/

function getCategoryList(deviceId) {
    return director.sendDeviceCommandPromise(deviceId,"GET_CATEGORY_LIST", {})
    .then(function(result) {
        var jsonResult=rh.parser.toJson(result,{sanitize:false, object:true, coerce:true});
        jsonResult=rh.getDerefValue("c4soap.categories.category",jsonResult,true);

        var list=[];
        for (var i in jsonResult) {
            var bi = jsonResult[i];
            list.push({ name: bi.name, id: bi.id });
        }

        return list;

    })

}

function getSeverityList(deviceId) {
    return director.sendDeviceCommandPromise(deviceId,"GET_SEVERITY_LIST", {})
    .then(function(result) {
        var jsonResult=rh.parser.toJson(result,{sanitize:false, object:true, coerce:true});
        jsonResult=rh.getDerefValue("c4soap.severities.severity",jsonResult,true);

        var list=[];
        for (var i in jsonResult) {
            var bi = jsonResult[i];
            list.push({ name: bi.name, id: bi.id });
        }

        return list;
    })
}

function getAttachmentProviderList(deviceId) {
    return director.sendDeviceCommandPromise(deviceId,"GET_ATTACHMENT_PROVIDER_LIST", {})
    .then(function(result) {
        var jsonResult=rh.parser.toJson(result,{sanitize:false, object:true, coerce:true});
        jsonResult=rh.getDerefValue("c4soap.attachment_providers.attachment_provider",jsonResult,true);

        var list=[];
        for (var i in jsonResult) {
            var bi = jsonResult[i];
            if(bi && bi.attachment_type && Array.isArray(bi.attachment_type)){
                for(var j in bi.attachment_type) {
                    var attachmentType=bi.attachment_type[j];
                    var item=director.ItemTableIndexedByDevice[bi.id];
                    list.push({ name: item.name + " : " + attachmentType.custom_description, id: bi.id+":"+attachmentType.id });                    
                }
            }
        }

        return list;

    })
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
        getCategoryList(deviceId),
        getSeverityList(deviceId),
        getAttachmentProviderList(deviceId),
        getTemplateList(deviceId)
    ])
	.then(function(results) {
        //send a template notification
        commands.push({label:"Send Push Notification by Template",id:0,display:"Send Push Notification \"PARAM:0\"", 
            command: "SEND_NOTIFICATION", params: [
                {name:"TEMPLATE_ID", type:"LIST", values:results[3], valueField:"id",valueDisplay:"{name}", valueType:"INTEGER"}
            ]
        });


        //send a dynamic notification
        var params=[
            {name:"CATEGORY", type:"LIST", values:results[0], valueField:"id",valueDisplay:"{name}", valueType:"INTEGER"},
            {name:"SEVERITY", type:"LIST", values:results[1], valueField:"id",valueDisplay:"{name}", valueType:"INTEGER"},
            {name:"ADD_TIMESTAMP", type: "LIST", values:[{name:"Yes", id:1},{name:"No", id:0}], valueField:"id",valueDisplay:"{name}", valueType:"INTEGER", default: 1},
            {name:"SUBJECT", type: "STRING" },
            {name:"MESSAGE", type: "STRING" }
        ];

/*  until 3.0 comment out.
        if(results[3].length>0)
            params.push({name:"attachment", type:"LIST", values:results[2], valueField:"id",valueDisplay:"{name}", valueType:"STRING"});
        */

        commands.push({label:"Send Push Notification",id:1,display:"Send Push Notification with subject \"PARAM:3\", category \"PARAM:0\" and severity \"PARAM:1\"", 
            command: "SEND_NOTIFICATION:JSON", params: params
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
//handle those here; forward the rest back to programmingHelper

exports.buildCommandConditional = function (cond) {
    var name;
    if(cond.conditional) name = cond.conditional;
    else name=cond.command;

    //special programming commands for blinds  "SET_LEVEL_TARGET:LEVEL_TARGET_OPEN", "SET_LEVEL_TARGET:LEVEL_TARGET_CLOSED"  
    //regular "SET_LEVEL_TARGET" is handled via the usual path.
    var xml="";
    var nameParts=name.split(/:/);
    if(nameParts.length==2) {
        name=nameParts[0];
        var category=nameParts[1];
        cond.command=name;

        if(name=="SEND_NOTIFICATION" && category=="JSON") {
            if(cond.params&& cond.params["attachment"]) {
                var attachment_params=cond.params["attachment"].split(/:/);
                if(attachment_params.length==2) {
                    cond.params["ATTACHMENT_OWNER"]={"type": "INTEGER", "value": attachment_params[0] };
                    cond.params["ATTACHMENT_ID"]={"type": "INTEGER", "value": attachment_params[1] };
                    delete cond.params["attachment"];
                }
            }
        }

    }
}

