// Fill rules reach Illustrator, also when they are all that changes, and read back.
//@paper
new CompoundPath({
    children: [
        Path.rectangle({ point: [0, 0], size: [100, 100] }),
        Path.rectangle({ point: [25, 25], size: [50, 50] })
    ],
    fillColor: 'black', strokeColor: null, fillRule: 'evenodd'
});
Path.rectangle({ point: [200, 0], size: [50, 50], fillColor: 'red', strokeColor: null });
//@jsx
var d = app.activeDocument, paths = d.compoundPathItems[0].pathItems, plain;
for (var i = 0; i < d.pathItems.length; i++)
    if (d.pathItems[i].parent.typename != 'CompoundPathItem') plain = d.pathItems[i];
[paths[0].evenodd, paths[1].evenodd, plain.evenodd].join(' ')
//@expect
true true false
//@paper
project.getItem({ class: CompoundPath }).fillRule = 'nonzero';
//@jsx
app.activeDocument.compoundPathItems[0].pathItems[0].evenodd
//@expect
false
//@jsx
var d = app.activeDocument;
d.selection = null;
var square = d.pathItems.rectangle(0, 300, 40, 40);
square.evenodd = true;
square.selected = true;
'ok'
//@expect
ok
//@paper
print(project.selectedItems.filter(function(item) { return item instanceof Path; })[0].fillRule,
    project.currentStyle.fillRule);
//@expect
evenodd evenodd
