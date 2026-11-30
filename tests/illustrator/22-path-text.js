// Text on a path becomes Illustrator's text on a path, along its path, which follows when the
// script changes it.
//@paper
var text = new PathText(new Path([[40, 100], [240, 100]]));
text.content = 'Along';
text.textPath.segments[1].point.x = 340;
//@jsx
var t = app.activeDocument.textFrames[0];
[t.kind == TextType.PATHTEXT, Math.round(t.textPath.width), t.contents].join(' ')
//@expect
true 300 Along
