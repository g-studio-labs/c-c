package handler

import (
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"reflect"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// TestEmptyAnswersAreWhatTheCoreReads writes what each answer looks like with
// nothing in it: a nil slice is `null`, not `[]`. Two shapes of each: the zero
// value, and the one where every list holds one row with nothing in it, so the
// inside of the rows is seen too. The core reads them all with its own types
// (`core/src/empty_answers.rs`); a made up server that answers `[]` hides it.
func TestEmptyAnswersAreWhatTheCoreReads(t *testing.T) {
	said := map[string]string{
		"CollectionNode.Type":       "folder",
		"Deployable.OnCINotify":     "record",
		"DeployableSecretRef.Usage": "runtime",
		"PinView.Kind":              "task",
		"ProvisioningRequest.Risk":  "read",
		"RequestView.Status":        "open",
		"ZipEntry.Kind":             "text",
	}
	answers := map[string]any{}
	for _, answer := range []any{
		ZipListing{},
		docResponse{},
		domain.AccountLinkInfo{},
		domain.ActionRecordView{},
		domain.ActivityPage{},
		domain.AgentTokenResponse{},
		domain.AuthorityRuleView{},
		domain.BackupRecipient{},
		domain.BackupTarget{},
		domain.Backup{},
		domain.BasecampAvailableProject{},
		domain.BasecampLink{},
		domain.BasecampPerson{},
		domain.BasecampStatus{},
		domain.BoardResponse{},
		domain.BriefView{},
		domain.CIKeyResponse{},
		domain.CallInviteResponse{},
		domain.CallMessageResponse{},
		domain.CallSessionResponse{},
		domain.ChatLatest{},
		domain.ChatMessageResponse{},
		domain.ChatUnread{},
		domain.CollectionDetailResponse{},
		domain.CollectionListItem{},
		domain.DMGroupInfo{},
		domain.DMMessageResponse{},
		domain.DMSummary{},
		domain.DeployableSecretRef{},
		domain.Deployable{},
		domain.DeploymentSummary{},
		domain.Deployment{},
		domain.DeviceSession{},
		domain.DocCoverage{},
		domain.DocPageHit{},
		domain.DocPageTreeItem{},
		domain.DocPageVersion{},
		domain.DocPageView{Page: &domain.DocPage{}},
		domain.DocSectionHit{},
		domain.DocShareResponse{},
		domain.EffectiveConfig{},
		domain.GitHubRepo{},
		domain.GitHubStatusResponse{},
		domain.GoalDetail{},
		domain.GoalSummary{},
		domain.ImageBuild{},
		domain.IntegrationResponse{},
		domain.InvitationResponse{},
		domain.K8sHealth{},
		domain.K8sRoutesResponse{},
		domain.MeetTokenResponse{},
		domain.MeetingOccurrence{},
		domain.MeetingResponse{},
		domain.MemberPointMessage{},
		domain.MemberPoints{},
		domain.MemberPoint{},
		domain.MemberResponse{},
		domain.NoteExport{},
		domain.NoteTrashItem{},
		domain.NoteTreeItem{},
		domain.Note{},
		domain.NotificationFeed{},
		domain.NotificationPrefs{},
		domain.OpenTask{},
		domain.OrgDocShareResponse{},
		domain.OrgSkillDetail{},
		domain.OrgSkillSummary{},
		domain.OrganizationResponse{},
		domain.PackageResponse{},
		domain.PasskeyInfo{},
		domain.PinView{},
		domain.PointWait{},
		domain.PostDetailResponse{},
		domain.PostPage{},
		domain.ProvisioningRequestResponse{},
		domain.ProvisioningRunResponse{},
		domain.RecordingPolicy{},
		domain.RecordingResponse{},
		domain.RepoDocResponse{},
		domain.RepoDocsGroup{},
		domain.ReportListResult{},
		domain.ReportProjectResponse{},
		domain.RequestView{},
		domain.SearchResults{},
		domain.SecretRotationResponse{},
		domain.ServerConfigSummary{},
		domain.ServerResponse{},
		domain.ServerTemplateResponse{},
		domain.Session{},
		domain.ShareInfo{},
		domain.SpaceTree{},
		domain.TaskAgent{},
		domain.TaskDetail{},
		domain.TaskStatus{},
		domain.TaskTag{},
		domain.Item{},
		domain.TelemetryDeviceDetail{},
		domain.TokenResponse{},
		domain.UpdateNoteResult{Note: &domain.Note{}},
		domain.UserResponse{},
		domain.UserSummary{},
		domain.VoiceTokenResponse{},
		domain.WaitingGuest{},
		domain.WorkingNow{},
		incidentList{},
		noteDetail{Note: &domain.Note{}},
		service.RepoCommit{},
		service.RepoWorkflow{},
	} {
		kind := reflect.TypeOf(answer)
		shapes := []any{}
		for _, shape := range []reflect.Value{reflect.ValueOf(answer), oneRowEach(kind, 4)} {
			shape = inPlace(shape)
			say(shape, said)
			shapes = append(shapes, shape.Interface())
		}
		answers[kind.Name()] = shapes
	}
	got, err := json.MarshalIndent(answers, "", " ")
	if err != nil {
		t.Fatal(err)
	}
	got = append(got, '\n')
	file := filepath.Join("..", "..", "..", "..", "core", "tests", "fixtures", "empty_answers.json")
	if os.Getenv("UPDATE_CORE_FIXTURES") != "" {
		if err := os.WriteFile(file, got, 0o644); err != nil {
			t.Fatal(err)
		}
		return
	}
	want, err := os.ReadFile(file)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(got, want) {
		t.Error("an empty answer changed its shape: run this test with UPDATE_CORE_FIXTURES=1 and then `cargo test` in core/")
	}
}

func oneRowEach(kind reflect.Type, depth int) reflect.Value {
	value := reflect.New(kind).Elem()
	if depth == 0 || kind.PkgPath() == "time" {
		return value
	}
	switch kind.Kind() {
	case reflect.Struct:
		for i := range kind.NumField() {
			if kind.Field(i).IsExported() {
				value.Field(i).Set(oneRowEach(kind.Field(i).Type, depth))
			}
		}
	case reflect.Slice:
		if kind.Elem().Kind() == reflect.Struct {
			value = reflect.Append(value, oneRowEach(kind.Elem(), depth-1))
		}
	case reflect.Pointer:
		if kind.Elem().Kind() == reflect.Struct && kind.Elem().PkgPath() != "time" {
			value = oneRowEach(kind.Elem(), depth-1).Addr()
		}
	}
	return value
}

// inPlace is the same value where its fields can be set.
func inPlace(value reflect.Value) reflect.Value {
	place := reflect.New(value.Type()).Elem()
	place.Set(value)
	return place
}

// say fills the words the server never leaves empty.
func say(value reflect.Value, said map[string]string) {
	switch value.Kind() {
	case reflect.Struct:
		for i := range value.NumField() {
			field := value.Type().Field(i)
			if word, ok := said[value.Type().Name()+"."+field.Name]; ok {
				value.Field(i).SetString(word)
			} else if field.IsExported() {
				say(value.Field(i), said)
			}
		}
	case reflect.Slice:
		for i := range value.Len() {
			say(value.Index(i), said)
		}
	case reflect.Pointer:
		if !value.IsNil() {
			say(value.Elem(), said)
		}
	}
}
