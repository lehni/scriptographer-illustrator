// What a script draws over the document stays shown while its tool drags.
//@paper
var box = Path.rectangle({ point: [10, 20], size: [100, 50], name: 'box' });
box.onDraw = function(event) {
    var ctx = event.context;
    ctx.strokeStyle = 'blue';
    ctx.strokeRect(this.bounds.x, this.bounds.y, this.bounds.width, this.bounds.height);
};
// The console keeps its tool from earlier runs:
tool.onMouseDown = tool.onMouseDrag = tool.onMouseUp = tool.onMouseMove = null;
tool.onMouseDrag = function(event) {
    box.position += event.delta;
};
//@tool
select
down 50 40
//@overlay
//@expect
drawn
//@tool
drag 60 40
//@overlay
//@expect
drawn
//@tool
drag 70 50
//@overlay
//@expect
drawn
//@tool
up 70 50
//@overlay
//@expect
drawn
