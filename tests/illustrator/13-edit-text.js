// Scripts change the document's text: its content, its character style and its position.
//@jsx
var t = app.activeDocument.textFrames.add();
t.contents = "Hello";
t.textRange.characterAttributes.size = 24;
t.name = "greeting";
t.note = t.anchor.join(',');
"ok"
//@paper
var text = project.activeLayer.children['greeting'];
text.content = 'Bye';
text.fontSize = 36;
text.translate(10, 20);
//@jsx
var t = app.activeDocument.textFrames[0];
var before = t.note.split(',');
[
    t.contents, t.textRange.characterAttributes.size,
    Math.round(t.anchor[0] - before[0]), Math.round(t.anchor[1] - before[1])
].join(' ')
//@expect
Bye 36 10 -20
