// Scripts read, add, change and remove a document's artboards, which keep their identity as
// others are removed; a project of a script's own has none.
//@paper
var artboard = project.artboards[0];
print(project.artboards.length, project.activeArtboard.name === artboard.name, artboard.locked);
Path.rectangle({ rectangle: artboard.bounds });
//@expect
1 true false
//@jsx
var bounds = app.activeDocument.pathItems[0].geometricBounds;
var rect = app.activeDocument.artboards[0].artboardRect;
var same = true;
for (var i = 0; i < 4; i++) same = same && Math.abs(bounds[i] - rect[i]) < 0.01;
app.activeDocument.pathItems[0].remove();
same
//@expect
true
//@paper
var first = project.artboards[0];
var added = project.addArtboard({ bounds: [1000, 0, 200, 100], name: 'Added' });
print(project.artboards.length, added.index, added.name, added.bounds);
added.bounds = [1000, 50, 300, 150];
added.name = 'Renamed';
project.activeArtboard = added;
print(added.bounds, added.name, project.activeArtboard.index);
//@expect
2 1 Added { x: 1000, y: 0, width: 200, height: 100 }
{ x: 1000, y: 50, width: 300, height: 150 } Renamed 1
//@jsx
var document = app.activeDocument;
document.artboards.length + ' ' + document.artboards[1].name + ' ' +
  document.artboards.getActiveArtboardIndex()
//@expect
2 Renamed 1
//@paper
var first = project.artboards[0];
var added = project.artboards[1];
var original = first.name;
first.name = 'Renamed too';
first.name = '';
var name = first.name;
first.remove();
print(name === original, added.index, project.artboards.length);
try {
  first.name;
} catch (error) {
  print(error.message);
}
try {
  added.remove();
} catch (error) {
  print(error.message);
}
//@expect
true 0 1
Invalid artboard: it was removed.
Unable to remove 'Renamed': a document keeps one artboard.
//@paper
var scratch = new Project();
print(scratch.artboards.length, scratch.activeArtboard);
try {
  scratch.addArtboard({ bounds: [0, 0, 10, 10] });
} catch (error) {
  print(error.message);
}
scratch.remove();
//@expect
0 null
Invalid project: not a document of the app.
