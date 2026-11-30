// What another tool changes reaches the tool script once its tool is picked again.
//@jsx
app.activeDocument.pathItems.rectangle(-20, 10, 100, 50).name = 'box';
"ok"
//@paper
// The console keeps its tool from earlier runs:
tool.onMouseDown = tool.onMouseDrag = tool.onMouseUp = tool.onMouseMove = null;
tool.onMouseDown = function(event) {
    print(Math.round(project.activeLayer.children['box'].bounds.x));
};
//@tool
select
down 0 0
up 0 0
//@expect
10
//@jsx
app.activeDocument.pathItems[0].translate(30, 0);
"ok"
//@tool
deselect
select
down 0 0
up 0 0
//@expect
40
