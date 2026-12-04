// Paper.js's shapes become Illustrator's rectangles, rounded ones and ellipses, at their size and
// place, and follow when a script moves them.
//@paper
Shape.rectangle({ point: [0, 0], size: [100, 50], radius: 10, fillColor: 'red', name: 'box' });
Shape.circle({ center: [200, 25], radius: 25, fillColor: 'blue', name: 'dot' });
//@jsx
var d = app.activeDocument, out = [];
for (var i = d.pathItems.length - 1; i >= 0; i--) {
    var item = d.pathItems[i];
    out.push([Math.round(item.left), Math.round(item.width), Math.round(item.height),
        Math.round(item.fillColor.red)].join(' '));
}
out.join(', ')
//@expect
0 100 50 255, 175 50 50 0
//@paper
project.getItem({ name: 'dot' }).position.x += 10;
//@jsx
Math.round(app.activeDocument.pathItems[0].left)
//@expect
185
