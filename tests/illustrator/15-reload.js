// What another tool changes reaches the items a script already loaded.
//@jsx
var p = app.activeDocument.pathItems.rectangle(-20, 10, 100, 50);
p.name = 'box';
"ok"
//@paper
var box = project.activeLayer.children['box'];
print(Math.round(box.bounds.x));
//@expect
10
//@jsx
app.activeDocument.pathItems[0].translate(30, 0);
"ok"
//@paper
print(Math.round(project.activeLayer.children['box'].bounds.x));
//@expect
40
