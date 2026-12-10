// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var Promise = require("bluebird");
var execAsync = Promise.promisify(require("child_process").exec);
exports.executeSmbclientCmd = function (arg1, arg2, arg3, arg4, arg5) {
  var items = ["-U", arg2];
  items.push(arg1);
  if (!arg3) items.push("-N");
  if (arg4) {
    items.push("-W " + arg4);
  }
  var undefined_2 = undefined;
  if (arg5) undefined_2 = {
    cwd: arg5
  };
  return execAsync("smbclient " + items.join(" "), undefined_2);
};
exports.executeNmblookup = function (arg1_2, arg2_2) {
  var undefined_3 = undefined;
  if (arg2_2) undefined_3 = {
    cwd: arg2_2
  };
  return execAsync("nmblookup " + arg1_2, undefined_3);
};
exports.getSmbShareList = function (arg1_3, arg2_3, arg3_2, arg4_2) {
  return exports.executeSmbclientCmd("-L " + arg1_3, arg2_3, arg3_2, arg4_2, undefined).then(function (arg1_4, arg2_4) {
    var value = arg1_4 + arg2_4;
    var value_2 = value.split(/\n/im);
    var items_2 = [];
    for (var value_3 = 0; value_3 < value_2.length; value_3++) {
      var value_4 = value_2[value_3].match(/\s*(.+?)\s+(Disk)\s+(.+)$/);
      if (Array.isArray(value_4) && value_4[2] == "Disk") {
        items_2.push({
          name: value_4[1],
          desc: value_4[3]
        });
      }
    }
    return items_2;
  });
};
exports.getSmbServers = function () {
  return exports.executeNmblookup("-B 255.255.255.255 -S '*'", undefined).then(function (arg1_5, arg2_5) {
    var value_5 = arg1_5 + arg2_5;
    var value_6 = value_5.split(/\n/im);
    var items_3 = [];
    var value_7 = "";
    for (var value_8 = 0; value_8 < value_6.length; value_8++) {
      var value_9 = value_6[value_8].match(/Looking up status of (.+)$/);
      if (value_9 && Array.isArray(value_9)) value_7 = value_9[1];
      var value_10 = value_6[value_8].match(/\s*(.+?)\s+\<00\> -         B \<ACTIVE\>/);
      if (Array.isArray(value_10)) {
        items_3.push({
          host: value_7,
          name: value_10[1]
        });
      }
    }
    return items_3;
  });
};
