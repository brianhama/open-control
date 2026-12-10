var fs=require('fs-extra');
var zlib = require('zlib');

var finder = require('findit')(process.argv[2] || './node_modules');
var path = require('path');

var dryRun = process.argv.length > 3 && process.argv[3] === 'dryrun';
console.log('dryrun = ' + dryRun);

var dirsToRemove = [
	'examples',
	'example',
	'samples',
	'tests',
	'test',
	'testData',
	'coverage',
	'benchmark',
	'docs',
	'doc',
	'libexpat',
	'iconv',
	'.svn',
];

var filesToRemove = [
	'Makefile',
	'CHANGELOG',
	'.npmignore',
	'.gitmodules',
	'.svn',
	'.gitignore',
	'test-mystic-library.xml',
	'configure',
	'benchmark.html',
];

var filesToRemoveByRegex = [
	/\.h$/,
	/\.png$/,
	/\.yml$/,
	/\.jshintrc$/,
	/\.md$/,
	/^README/,
];

var aPaths=[];
finder.on('directory', function (dir, stat, stop) {
    var base = path.basename(dir);
    if (dirsToRemove.indexOf(base) >= 0) {
		aPaths.push(dir);
	}
});

finder.on('file', function (file, stat) {
	var fname=path.basename(file);
	if (filesToRemove.indexOf(fname) >= 0) {
		aPaths.push(file);
	}
	if (filesToRemoveByRegex.some(function(re) { return fname.match(re); })
		&& file.indexOf('socket.io-client') == -1
		) {
		aPaths.push(file);
	}
});

finder.on('link', function (link, stat) {
});

finder.on('end', function() {
	for(var i=0;i<aPaths.length;i++) {
		console.log("removing " + aPaths[i]);
		if (!dryRun) {
			fs.remove(aPaths[i], function (err) {
				if (err) {
					console.error(err);
				}
			});
		}
	}
})

//for future - add compressed unimportant files to be overlaid after the fact.
function compressFile(filename) {

	var inp = fs.createReadStream(filename);
	var out = fs.createWriteStream(filename + '.gz');
	inp.pipe(zlib.createGzip()).pipe(out);

}
