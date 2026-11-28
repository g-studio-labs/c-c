package domain

import "testing"

// De qué lado está una persona de Basecamp (command-and-control-581).
//
// Roturas que atrapa: tomar a alguien de otra empresa por del equipo sin
// casar (o al revés); que un cliente casado cuente como del equipo; dar un
// lado sin empresa o sin nadie casado de quien sacar la del equipo.
func TestBasecampPersonSide(t *testing.T) {
	team := map[int64]bool{1: true}
	cases := []struct {
		name                   string
		client, matched        bool
		company                int64
		teams                  map[int64]bool
		wantExternal, wantTeam bool
	}{
		{"a client", true, false, 1, team, true, false},
		{"a matched client", true, true, 1, team, true, false},
		{"a matched member", false, true, 9, team, false, true},
		{"the team's company, unmatched", false, false, 1, team, false, true},
		{"another company", false, false, 3, team, true, false},
		{"no company", false, false, 0, team, false, false},
		{"nobody matched yet", false, false, 3, map[int64]bool{}, false, false},
	}
	for _, c := range cases {
		ext, tm := BasecampPersonSide(c.client, c.matched, c.company, c.teams)
		if ext != c.wantExternal || tm != c.wantTeam {
			t.Errorf("%s: external=%v team=%v, want %v %v", c.name, ext, tm, c.wantExternal, c.wantTeam)
		}
	}
}
