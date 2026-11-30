// A path a script makes becomes a path in the document, with its fill, at its place: Paper.js's
// y axis points down from the artboard's top left, Illustrator's up.
//@paper
new Path.Circle({ center: [100, 100], radius: 50, fillColor: 'red' });
//@jsx
var p = app.activeDocument.pathItems[0];
var b = p.geometricBounds;
[p.pathPoints.length, p.closed, p.filled, p.fillColor.red, p.fillColor.green, b.join(" ")].join(",")
//@expect
4,true,true,255,0,50 -50 150 -150
