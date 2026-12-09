// Scripts see every open document as a project, and draw in one that isn't in front, which
// stays behind the one the user works in.
//@jsx
var front = app.activeDocument;
app.documents.add(DocumentColorSpace.RGB).pathItems.rectangle(0, 0, 10, 10);
front.activate();
app.documents.length
//@expect
2
//@paper
var others = paper.projects.filter(function (other) {
  return other.host && other !== project;
});
var other = others[0];
print(others.length, other.layers[0].children.length);
other.activate();
Path.circle({ center: [50, 50], radius: 20 });
//@expect
1 1
//@jsx
var other = app.documents[1];
var result = app.activeDocument.pathItems.length + ' ' + other.pathItems.length;
other.close(SaveOptions.DONOTSAVECHANGES);
result
//@expect
0 2
