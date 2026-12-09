// Scripts save, export, create and close documents, and know their names, files and whether
// they changed; a project of a script's own is no document.
//@paper
var document = project;
var scratch = new Project();
document.activate();
var formats = Project.exportFormats.map(function (entry) {
  return entry.format;
});
print(scratch.name, scratch.file, formats.includes('svg'), formats.includes('pdf'));
scratch.remove();
//@expect
null null true true
//@paper
project.save('/tmp/scriptographer-48.ai').then(function () {
  print(project.name, project.file.path.endsWith('/tmp/scriptographer-48.ai'), project.modified);
  return project.export('/tmp/scriptographer-48.svg');
}).then(function () {
  print(new LocalFile('/tmp/scriptographer-48.svg').size > 0);
});
//@expect
scriptographer-48.ai true false
true
//@paper
Path.rectangle({ point: [0, 0], size: [10, 10] });
project.close().catch(function (error) {
  print(error.message);
});
//@expect
Unable to close 'scriptographer-48.ai': it has unsaved changes.
//@paper
Project.create([200, 100]).then(function (created) {
  print(created.name !== null, paper.projects.includes(created), created.modified);
  return created.close({ discard: true }).then(function () {
    print(paper.projects.includes(created));
  });
});
//@expect
true true false
false
//@paper
Project.open('/tmp/scriptographer-48.svg').then(function (opened) {
  print(opened.name, paper.projects.includes(opened), opened !== project);
  return opened.close();
});
//@expect
scriptographer-48.svg true true
//@paper
Project.create().then(function (created) {
  return created.show();
});
//@jsx
var shown = app.activeDocument;
var result = (shown.pathItems.length === 0) + ' ' + app.documents.length;
shown.close(SaveOptions.DONOTSAVECHANGES);
result
//@expect
true 2
