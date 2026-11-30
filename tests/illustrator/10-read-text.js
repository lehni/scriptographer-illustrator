// Scripts read the document's text: point text is a PointText with its content and character style.
//@jsx
var t = app.activeDocument.textFrames.add();
t.contents = "Hello";
t.textRange.characterAttributes.size = 24;
t.name = "greeting";
"ok"
//@paper
var text = project.activeLayer.children['greeting'];
print([text.className, text.content, text.fontSize].join(' '));
//@expect
PointText Hello 24
