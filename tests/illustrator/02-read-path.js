// A script reads the document's art: its class, name and bounds, in Paper.js's coordinates.
//@jsx
var r = app.activeDocument.pathItems.rectangle(-20, 10, 100, 50);
r.name = "box";
"ok"
//@paper
var item = project.activeLayer.children['box'];
var b = item.bounds;
print([item.className, b.x, b.y, b.width, b.height].join(' '));
//@expect
Path 10 20 100 50
