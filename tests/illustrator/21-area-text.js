// Area text becomes Illustrator's area text, in its path, with its columns.
//@paper
var text = new AreaText(new Rectangle(40, 40, 400, 200));
text.columns = 2;
text.gutter = 20;
text.content = 'One paragraph\nAnd a second one';
//@jsx
var t = app.activeDocument.textFrames[0];
[t.kind == TextType.AREATEXT, t.columnCount, t.columnGutter, Math.round(t.textPath.width),
    t.contents.replace(/\r/g, '|')].join(' ')
//@expect
true 2 20 400 One paragraph|And a second one
