// A script's changes to the document's art reach it.
//@jsx
app.activeDocument.pathItems.rectangle(-20, 10, 100, 50).name = "box";
"ok"
//@paper
project.activeLayer.children['box'].fillColor = 'blue';
//@jsx
var c = app.activeDocument.pathItems[0].fillColor;
[c.red, c.green, c.blue].join(",")
//@expect
0,0,255
