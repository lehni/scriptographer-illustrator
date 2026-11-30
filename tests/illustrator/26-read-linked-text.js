// Linked area text in the document reads as text items of one story, with their columns.
//@jsx
var d = app.activeDocument;
var r1 = d.pathItems.rectangle(-40, 40, 100, 30);
var a = d.textFrames.areaText(r1);
a.columnCount = 2;
var r2 = d.pathItems.rectangle(-100, 40, 100, 30);
var b = d.textFrames.areaText(r2, TextOrientation.HORIZONTAL, a);
// Set once linked, as text that overflows a frame of its own is cut:
a.story.textRange.contents = 'Words that flow on from the first frame into the second one, as they do not fit';
"ok"
//@paper
var items = project.activeLayer.children;
var first = items[0], second = items[1];
print(first.className, first.story === second.story, first.columns, second.columns,
        first.story.content.length);
//@expect
AreaText true 2 1 79
