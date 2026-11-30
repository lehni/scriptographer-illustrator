// A script's tool draws what the user drags.
//@paper
var path;
tool.onMouseDown = function(event) {
    path = new Path({ strokeColor: 'black', name: 'drawn' });
    path.add(event.point);
};
tool.onMouseDrag = function(event) {
    path.add(event.point);
};
tool.onMouseUp = function(event) {
    print(path.segments.length);
};
//@tool
select
down 10 10
drag 50 10
drag 100 50
up 100 50
//@expect
3
//@jsx
app.activeDocument.pathItems[0].pathPoints.length
//@expect
3
