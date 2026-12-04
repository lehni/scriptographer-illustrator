// New text takes the Type tool's style, black without a stroke, whatever the current fill and
// stroke of paths are.
//@jsx
var d = app.activeDocument, white = new RGBColor();
white.red = white.green = white.blue = 255;
d.defaultFilled = true;
d.defaultFillColor = white;
'ok'
//@expect
ok
//@paper
var text = new AreaText(new Rectangle(40, 40, 200, 100));
text.content = 'Text';
var point = new PointText([40, 200]);
point.content = 'Point';
//@jsx
function colorName(color) {
    if (color.typename == 'GrayColor' && Math.round(color.gray) == 100) return 'black';
    if (color.typename == 'RGBColor' && color.red + color.green + color.blue == 0) return 'black';
    return color.typename;
}
var d = app.activeDocument, out = [];
for (var i = 0; i < d.textFrames.length; i++)
    out.push(colorName(d.textFrames[i].textRange.characterAttributes.fillColor));
out.join(', ')
//@expect
black, black
