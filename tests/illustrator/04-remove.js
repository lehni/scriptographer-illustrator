// Art a script removes leaves the document.
//@jsx
var d = app.activeDocument;
d.pathItems.rectangle(0, 0, 10, 10).name = "keep";
d.pathItems.rectangle(0, 20, 10, 10).name = "remove";
"ok"
//@paper
project.activeLayer.children['remove'].remove();
//@jsx
var d = app.activeDocument;
[d.pathItems.length, d.pathItems[0].name].join(",")
//@expect
1,keep
