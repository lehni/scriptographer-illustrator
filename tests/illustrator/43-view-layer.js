// Scripts' view and active layer are Illustrator's document window and current layer, both ways.
//@jsx
var d = app.activeDocument;
d.activeView.zoom = 2;
var second = d.layers.add();
second.name = 'second';
'ok'
//@expect
ok
//@paper
print(view.zoom, project.activeLayer.name);
//@expect
2 second
//@paper
view.zoom = 0.5;
view.center = [300, 300];
project.layers.filter(function(layer) { return layer.name != 'second'; })[0].activate();
//@jsx
var d = app.activeDocument;
[Math.round(d.activeView.zoom * 100), d.activeLayer.name == 'second' ? 'second' : 'other'].join(' ')
//@expect
50 other
//@paper
print(view.zoom, view.center.round());
//@expect
0.5 { x: 300, y: 300 }
