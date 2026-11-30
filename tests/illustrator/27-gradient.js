// Gradients become Illustrator's: linear and radial, with their stops, offsets and opacity.
//@paper
var rect = Path.rectangle({ point: [0, 0], size: [200, 100] });
rect.fillColor = {
    gradient: { stops: [['red', 0], [new Color(0, 0, 1, 0.5), 0.7]] },
    origin: [0, 50], destination: [200, 50]
};
var circle = Path.circle({ center: [400, 50], radius: 50 });
circle.fillColor = {
    gradient: { stops: ['yellow', 'green'], radial: true },
    origin: [400, 50], destination: [450, 50]
};
//@jsx
var d = app.activeDocument;
var c = d.pathItems[0].fillColor, r = d.pathItems[1].fillColor;
[r.typename, r.gradient.type == GradientType.LINEAR, r.gradient.gradientStops.length,
    Math.round(r.gradient.gradientStops[1].rampPoint), Math.round(r.gradient.gradientStops[1].opacity),
    c.gradient.type == GradientType.RADIAL].join(' ')
//@expect
GradientColor true 2 70 50 true
