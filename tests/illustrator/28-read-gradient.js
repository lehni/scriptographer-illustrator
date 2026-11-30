// Illustrator's gradients read as Paper.js's, with their stops and kind.
//@jsx
var d = app.activeDocument;
var g = d.gradients.add();
g.type = GradientType.RADIAL;
var p = d.pathItems.rectangle(0, 0, 100, 100);
var color = new GradientColor();
color.gradient = g;
p.fillColor = color;
"ok"
//@paper
var fill = project.activeLayer.firstChild.fillColor;
print(fill.type, fill.gradient.stops.length, fill.gradient.radial);
//@expect
gradient 2 true
