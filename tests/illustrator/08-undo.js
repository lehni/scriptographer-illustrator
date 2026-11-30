// What one run changes is one undo step.
//@paper
for (var i = 0; i < 3; i++) {
    new Path.Rectangle({ point: [i * 20, 0], size: [10, 10] });
}
//@jsx
var before = app.activeDocument.pathItems.length;
app.undo();
[before, app.activeDocument.pathItems.length].join(",")
//@expect
3,0
