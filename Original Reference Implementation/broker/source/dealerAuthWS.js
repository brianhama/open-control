// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var _ = require("lodash");
var request = require("request");
var url = "http://dealer.control4.com/services/AuthenticationService.svc/Login";
module.exports = function (arg1) {
  var value = {};
  value.Login = function (arg1_2, arg2, arg3) {
    request.put({
      url: url,
      json: {
        Username: arg1_2,
        Password: arg2
      }
    }, function (arg1_3, arg2_2, arg3_2) {
      if (arg2_2.statusCode == "200") arg3(arg1_3, arg3_2); else arg3({
        error: "status " + arg2_2.statusCode
      });
    });
  };
  return value;
};
