package domain

import "testing"

func TestAMessageGoesToOneSessionInTheAgreedOrder(t *testing.T) {
	back := PCCandidate{ID: "s-back", Name: "backend", Topic: "migraciones del servidor"}
	app := PCCandidate{ID: "s-app", Name: "android", Topic: "pantallas android"}
	main := PCCandidate{ID: "s-main", Name: "principal", Primary: true}
	all := []PCCandidate{back, app, main}

	cases := []struct {
		name  string
		route PCRoute
		live  []PCCandidate
		want  string
	}{
		{"nobody listening", PCRoute{Body: "hola"}, nil, ""},
		{"the chosen one wins over everything", PCRoute{Body: "@backend revisa android", Target: "s-main", Last: "s-back"}, all, "s-main"},
		{"named with @", PCRoute{Body: "@android, mira esto.", Last: "s-back"}, all, "s-app"},
		{"the one already talking", PCRoute{Body: "revisa las pantallas", Last: "s-back"}, all, "s-back"},
		{"the holder of the mentioned task", PCRoute{Body: "cómo va la tarea", Claimed: []string{"s-app"}}, all, "s-app"},
		{"the only matching topic", PCRoute{Body: "¿cómo van las migraciones?"}, all, "s-back"},
		{"a short word does not match a topic", PCRoute{Body: "del"}, all, "s-main"},
		{"two matching topics fall through", PCRoute{Body: "migraciones de android"}, all, "s-main"},
		{"the only one alive", PCRoute{Body: "hola"}, []PCCandidate{app}, "s-app"},
		{"in doubt without a main one, ask", PCRoute{Body: "hola"}, []PCCandidate{back, app}, ""},
		{"one that let it pass is out", PCRoute{Body: "hola", Target: "s-app", Tried: []string{"s-app"}}, []PCCandidate{back, app}, "s-back"},
		{"a name two sessions share decides nothing", PCRoute{Body: "@android"}, []PCCandidate{{ID: "s-1", Name: "android"}, {ID: "s-2", Name: "android"}}, ""},
		{"an email is not a mention", PCRoute{Body: "escribe a x@backend.dev"}, []PCCandidate{back, app, main}, "s-main"},
	}
	for _, c := range cases {
		if got := PickPCSession(c.route, c.live); got != c.want {
			t.Errorf("%s: got %q, want %q", c.name, got, c.want)
		}
	}
}

func TestPCTaskRefsReadsTheWholeSpaceKey(t *testing.T) {
	got := PCTaskRefs("revisa command-and-control-738 por favor")
	if len(got) != 1 || got[0].Slug != "command-and-control" || got[0].Seq != 738 {
		t.Fatalf("got %+v", got)
	}
}
