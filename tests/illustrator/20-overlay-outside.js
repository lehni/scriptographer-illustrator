// What a script draws over the document stays outside it: its art and its undo steps are the
// script's own.
//@paper
var box = Path.rectangle({ point: [10, 20], size: [100, 50], strokeColor: 'black', name: 'box' });
box.onDraw = function(event) {
    var ctx = event.context;
    ctx.fillStyle = 'red';
    ctx.fillRect(this.bounds.x, this.bounds.y, 20, 20);
    ctx.strokeStyle = 'blue';
    ctx.strokeRect(this.bounds.x, this.bounds.y, this.bounds.width, this.bounds.height);
};
// The console keeps its tool from earlier runs:
tool.onMouseDown = tool.onMouseDrag = tool.onMouseUp = tool.onMouseMove = null;
tool.onMouseMove = function(event) {
    box.position += [1, 0];
};
//@tool
select
move 0 0
move 1 0
//@overlay
//@expect
drawn
//@jsx
var d = app.activeDocument;
var count = d.pageItems.length;
app.undo(); app.undo(); app.undo();
[count, d.pageItems.length].join(",")
//@expect
1,0
