// New paths take Illustrator's current style, which is project.currentStyle, both ways.
//@jsx
var d = app.activeDocument;
d.selection = null;
var red = new RGBColor();
red.red = 255;
d.defaultFilled = true;
d.defaultFillColor = red;
d.defaultStroked = false;
'set'
//@expect
set
//@paper
var path = Path.circle({ center: [100, 100], radius: 50 });
print(path.fillColor.red, path.strokeColor);
project.currentStyle.fillColor = 'blue';
//@expect
1 null
//@jsx
var d = app.activeDocument;
[d.pathItems[0].fillColor.red, d.defaultFillColor.blue].join(' ')
//@expect
255 255
