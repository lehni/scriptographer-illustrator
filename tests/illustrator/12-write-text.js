// Scripts make point text, with its content, its character style and its position.
//@paper
new PointText({ point: [50, 100], content: 'Hi\nthere', fontSize: 30, fillColor: 'red' });
new PointText({ point: [60, 100], content: 'Ho', fontSize: 30 });
//@jsx
var frames = app.activeDocument.textFrames;
var hi = frames[1], ho = frames[0];
var chars = hi.textRange.characterAttributes;
[
    hi.contents.replace('\r', '|'), chars.size, Math.round(chars.fillColor.red),
    Math.round(ho.anchor[0] - hi.anchor[0]), Math.round(ho.anchor[1] - hi.anchor[1])
].join(' ')
//@expect
Hi|there 30 255 10 0
