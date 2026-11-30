// New items keep their names, and a script sees what changed in the document since it last ran.
//@paper
new Path.Rectangle({ point: [0, 0], size: [10, 10], name: 'a' });
//@jsx
app.activeDocument.pathItems[0].name
//@expect
a
//@jsx
app.activeDocument.pathItems[0].translate(100, 0);
"ok"
//@paper
print(project.activeLayer.children['a'].bounds.x);
//@expect
100
