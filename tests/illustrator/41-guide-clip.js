// Guides and clipping masks that scripts set reach the document, and come off it again.
//@paper
var mask = Path.rectangle({ point: [0, 0], size: [50, 50], name: 'mask' });
var dot = Path.circle({ center: [50, 50], radius: 40, fillColor: 'red', strokeColor: null });
var group = new Group([mask, dot]);
group.clipped = true;
var line = Path.line({ from: [0, 100], to: [200, 100], name: 'line' });
line.guide = true;
//@jsx
var d = app.activeDocument, clipped = 0, masks = 0, guides = 0;
for (var i = 0; i < d.groupItems.length; i++)
    if (d.groupItems[i].clipped) clipped++;
for (var i = 0; i < d.pathItems.length; i++) {
    if (d.pathItems[i].clipping) masks++;
    if (d.pathItems[i].guides) guides++;
}
[clipped, masks, guides].join(' ')
//@expect
1 1 1
//@paper
project.getItem({ name: 'mask' }).clipMask = false;
project.getItem({ name: 'line' }).guide = false;
//@jsx
var d = app.activeDocument, clipped = 0, masks = 0, guides = 0;
for (var i = 0; i < d.groupItems.length; i++)
    if (d.groupItems[i].clipped) clipped++;
for (var i = 0; i < d.pathItems.length; i++) {
    if (d.pathItems[i].clipping) masks++;
    if (d.pathItems[i].guides) guides++;
}
[clipped, masks, guides].join(' ')
//@expect
0 0 0
