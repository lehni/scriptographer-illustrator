// A colour's alpha is the opacity of the main fill or stroke, apart from the item's: written,
// and read again in a new document, which reads the art anew.
//@paper
Path.rectangle({
    point: [100, 100], size: [80, 80],
    fillColor: new Color(1, 0, 0, 0.5), strokeColor: new Color(0, 0, 1, 0.25), strokeWidth: 4
});
//@jsx
var d = app.activeDocument, other = app.documents.add(DocumentColorSpace.RGB);
var item = d.pathItems[0];
item.duplicate(other);
item.opacity
//@expect
100
//@paper
var path = project.getItem({ class: Path });
print(path.fillColor.alpha, path.strokeColor.alpha, path.opacity);
//@expect
0.5 0.25 1
//@jsx
app.activeDocument.close(SaveOptions.DONOTSAVECHANGES);
'ok'
//@expect
ok
