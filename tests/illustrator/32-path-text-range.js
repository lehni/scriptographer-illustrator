// Where text on a path runs, from its start offset to its end offset, is Illustrator's, both ways.
//@paper
var text = new PathText(new Path([[0, 100], [200, 100], [400, 100]]));
text.content = 'Along';
text.startOffset = 100;
text.endOffset = 300;
//@jsx
var t = app.activeDocument.textFrames[0];
[t.startTValue, t.endTValue].join(' ')
//@expect
0.5 1.5
//@jsx
var d = app.activeDocument;
var line = d.pathItems.add();
line.setEntirePath([[0, -300], [100, -300], [200, -300]]);
var other = d.textFrames.pathText(line);
other.contents = 'Read';
other.startTValue = 0.5;
"ok"
//@paper
// Made last, on top:
var read = project.activeLayer.lastChild;
print(read.className, Math.round(read.startOffset), read.endOffset);
//@expect
PathText 50 null
