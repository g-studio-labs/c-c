package domain

import "testing"

// La ontología es cerrada: cada relación dice qué une, y lo que no está no se
// guarda (command-and-control-348).
//
// Roturas que atrapa: una relación sin sus extremos (Allows diría que no a
// todo y se perdería en silencio); aceptar una arista al revés (una tarea que
// «se aplica» a una decisión); que un enlace a otra cosa o un id a medias
// cuente como enlace; repetir una cosa nombrada dos veces.
func TestEveryRelationIsDeclared(t *testing.T) {
	for _, r := range []Relation{RelMentions, RelRelatesTo, RelAppliesTo, RelOrigin, RelBlocks, RelParentOf, RelSupersedes, RelBitOn} {
		if ends, ok := RelationEnds[r]; !ok || len(ends.From) == 0 || len(ends.To) == 0 {
			t.Errorf("%s no dice qué une", r)
		}
	}
	if !RelAppliesTo.Allows(EntityDecision, EntityTask) || RelAppliesTo.Allows(EntityTask, EntityDecision) {
		t.Error("applies_to va de una decisión a lo que toca, no al revés")
	}
	if !RelMentions.Allows(EntityPage, EntityTask) || RelMentions.Allows(EntityPage, EntityServer) {
		t.Error("un texto nombra tareas, páginas, decisiones e incidentes; no servidores")
	}
	if Relation("inventada").Allows(EntityTask, EntityTask) {
		t.Error("una relación que no está declarada se acepta")
	}
	got := ExtractEntityLinks("[a](/tasks?task=00000000-0000-0000-0000-00000000000a) " +
		"[b](/tasks?doc=list:x&page=00000000-0000-0000-0000-00000000000b) otra vez /tasks?task=00000000-0000-0000-0000-00000000000a " +
		"/notes/00000000-0000-0000-0000-00000000000c ?task=0000-corto")
	if len(got) != 2 || got[0] != (EntityRef{EntityTask, "00000000-0000-0000-0000-00000000000a"}) ||
		got[1] != (EntityRef{EntityPage, "00000000-0000-0000-0000-00000000000b"}) {
		t.Errorf("enlaces: %+v", got)
	}
}

// Dos títulos se parecen por lo que dicen, no por sus artículos. Roturas que
// atrapa: contar «de», «la», «en»; distinguir mayúsculas o acentos.
func TestTitlesLookAlikeByWhatTheySay(t *testing.T) {
	if s := TitleSimilarity("La caída de la red", "La subida de la luz"); s != 0 {
		t.Errorf("sólo comparten artículos y se parecen %.2f", s)
	}
	if s := TitleSimilarity("Publicación en GHCR", "publicacion en ghcr"); s != 1 {
		t.Errorf("mayúsculas o acentos los separan: %.2f", s)
	}
}

// A tab is named by its node and key; a link that also opens a page is the
// page's, and a key that is not a tab is not a link.
func TestTabLinksAreNamedByNodeAndKey(t *testing.T) {
	const node = "00000000-0000-0000-0000-00000000000a"
	got := ExtractTabLinks("[r](/tasks?doc=list:" + node + "&tab=runbook) again /tasks?doc=list:" + node + "&tab=runbook " +
		"[p](/tasks?doc=space:" + node + "&tab=overview&page=00000000-0000-0000-0000-00000000000b) " +
		"[x](/tasks?doc=folder:" + node + "&tab=secrets) [s](/tasks?doc=folder:" + node + "&tab=links&section=y)")
	want := []TabLink{{DocOwnerList, node, DocRunbook}, {DocOwnerFolder, node, DocLinks}}
	if len(got) != len(want) || got[0] != want[0] || got[1] != want[1] {
		t.Errorf("tab links: %+v", got)
	}
	links := ExtractEntityLinks("/tasks?doc=list:x&page=00000000-0000-0000-0000-00000000000b&section=00000000-0000-0000-0000-00000000000c")
	if len(links) != 2 || links[1] != (EntityRef{EntitySection, "00000000-0000-0000-0000-00000000000c"}) {
		t.Errorf("a section link: %+v", links)
	}
}
