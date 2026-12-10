// Recovered from the shipped Broker 3.4.2 artifact. See ../RECOVERY.md.
var StatsD = require("hot-shots");
var stats;
function initializeStats() {
  stats = module.exports = new StatsD({
    telegraf: true,
    prefix: "broker."
  });
  stats.sendJsonText = function (arg1, arg2, arg3, arg4, arg5, arg6) {
    try {
      let arg1_2 = arg1;
      if (arg2 && arg2.length > 1440) {
        arg1_2 = "longStat";
        arg2 = JSON.stringify({
          stat: arg1_2,
          valueFragment: arg2.substring(0, 1440)
        });
      }
      stats.sendAll(arg1_2, arg2, arg3, arg4, arg5, arg6);
    } catch (error) {
      console.log(error);
    }
  };
}
initializeStats();
