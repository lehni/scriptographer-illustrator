// Rasters become Illustrator's raster art, where they are, and the host gives their pixels back.
//@paper
var raster = new Raster(new Size(20, 10));
raster.setPixel(0, 0, 'red');
raster.setPixel(19, 9, 'blue');
raster.position = [100, 100];
//@jsx
var r = app.activeDocument.rasterItems[0];
[Math.round(r.width), Math.round(r.height), Math.round(r.position[0]), Math.round(r.position[1])].join(' ')
//@expect
20 10 90 -95
//@paper
// What Paper.js asks for when it reads a raster of the document:
var raster = project.activeLayer.firstChild;
var canvas = project._hosting.host.getImage(raster.key);
var data = canvas.getContext('2d').getImageData(0, 0, 20, 10).data;
var json = JSON.parse(project._hosting.host.getContent(raster.key));
print(canvas.width, canvas.height, data[0], data[2], data[(9 * 20 + 19) * 4], data[(9 * 20 + 19) * 4 + 2],
    json[1].matrix.slice(4));
//@expect
20 10 255 0 0 255 [100, 100]
