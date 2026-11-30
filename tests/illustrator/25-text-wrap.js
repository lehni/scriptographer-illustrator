// An item's text wrap is Illustrator's: the area text below it flows around it.
//@paper
var words = 'Words that flow around a circle in their way, line by line, as far as they go.';
var wrapped = new AreaText(new Rectangle(40, 40, 200, 200));
wrapped.content = words;
var plain = new AreaText(new Rectangle(400, 40, 200, 200));
plain.content = words;
Path.circle({ center: [60, 60], radius: 30, fillColor: 'black', textWrap: { offset: 8 } });
//@jsx
var frames = app.activeDocument.textFrames;
// The frames are listed from the top:
var wrapped = frames[1], plain = frames[0];
[wrapped.lines[0].contents.length < plain.lines[0].contents.length].join(' ')
//@expect
true
