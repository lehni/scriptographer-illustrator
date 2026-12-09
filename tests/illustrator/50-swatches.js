// Scripts read the document's swatches, change global and spot colors with the art that uses
// them, and add and remove swatches.
//@jsx
var document = app.activeDocument;
var ink = document.spots.add();
var red = new RGBColor();
red.red = 255;
ink.name = 'Ink';
ink.colorType = ColorModel.SPOT;
ink.color = red;
var rectangle = document.pathItems.rectangle(0, 0, 10, 10);
rectangle.stroked = false;
var inkTint = new SpotColor();
inkTint.spot = ink;
inkTint.tint = 50;
rectangle.fillColor = inkTint;
rectangle.fillColor.typename + ' ' + rectangle.stroked
//@expect
SpotColor false
//@paper
var swatches = project.swatches;
var ink = project.swatchDefinitions.find(function (swatch) {
  return swatch.name === 'Ink';
});
var path = project.activeLayer.children[0];
print(
  swatches.includes(ink),
  swatches.every(function (swatch) { return swatch.key; }),
  ink.spot, ink.global, ink.color,
  path.fillColor.swatch === ink, path.fillColor.tint
);
ink.color = 'blue';
//@expect
true true true true { red: 1, green: 0, blue: 0 } true 0.5
//@jsx
var document = app.activeDocument;
var inkColor = document.spots.getByName('Ink').color;
var inkFill = document.pathItems[0].fillColor;
inkColor.red + ' ' + inkColor.blue + ' ' + inkFill.spot.name + ' ' + inkFill.tint
//@expect
0 255 Ink 50
//@paper
var made = project.addSwatch(new SwatchDefinition({ color: 'green', name: 'Made' }), {
  group: 'Scripted'
});
var plain = project.addSwatch(new SwatchDefinition({ color: 'yellow', name: 'Plain' }), {
  global: false
});
Path.rectangle({ point: [20, 0], size: [10, 10], fillColor: { swatch: made, tint: 0.25 } });
var other = Path.rectangle({ point: [40, 0], size: [10, 10], fillColor: { swatch: plain } });
print(made.key, made.group, plain.global, plain.group, other.fillColor.swatch);
//@expect
swatch/Made Scripted false null null
//@jsx
var document = app.activeDocument;
var scripted = document.swatchGroups.getByName('Scripted');
var madeFill = document.pathItems[1].fillColor;
scripted.getAllSwatches()[0].name + ' ' + madeFill.spot.name + ' ' + madeFill.tint + ' ' +
  document.swatches.getByName('Plain').color.typename + ' ' +
  document.pathItems[0].fillColor.typename
//@expect
Made Made 25 RGBColor RGBColor
//@paper
var ink = project.swatchDefinitions.find(function (swatch) {
  return swatch.name === 'Ink';
});
var inked = project.activeLayer.children[0];
var fade = project.addSwatch(
  new SwatchDefinition({ gradient: { stops: ['red', 'blue'] }, name: 'Fade' })
);
ink.global = false;
print(inked.fillColor.swatch, fade.key);
//@expect
null swatch/Fade
//@jsx
var document = app.activeDocument;
document.swatches.getByName('Ink').color.typename + ' ' +
  document.pageItems[2].fillColor.typename + ' ' +
  document.swatches.getByName('Fade').color.typename
//@expect
RGBColor RGBColor GradientColor
//@paper
var made = project.swatchDefinitions.find(function (swatch) {
  return swatch.name === 'Made';
});
var path = project.activeLayer.children[1];
made.remove();
var registration = project.swatchDefinitions.find(function (swatch) {
  return swatch.name === '[Registration]';
});
print(path.fillColor.swatch, path.fillColor.green > 0, project.swatches.includes(made));
try {
  registration.remove();
} catch (error) {
  print(error.message);
}
//@expect
null true false
Unable to remove '[Registration]': it is read-only.
//@jsx
var swatchNames = [];
var allSwatches = app.activeDocument.swatches;
for (var i = 0; i < allSwatches.length; i++) swatchNames.push(allSwatches[i].name);
(swatchNames.join(',').indexOf('Made') === -1) + ' ' + app.activeDocument.pathItems[1].fillColor.typename
//@expect
true RGBColor
