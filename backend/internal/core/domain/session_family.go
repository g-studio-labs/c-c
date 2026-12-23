package domain

import (
	"strings"
	"time"
)

// Session kinds. Empty is "unknown": sessions that signed in before cac kept
// this data, or clients that say nothing about themselves.
const (
	SessionKindWeb     = "web"
	SessionKindDesktop = "desktop"
	SessionKindAndroid = "android"
	SessionKindIOS     = "ios"
)

// DeviceInfo is what a client says about itself. It is a label for its owner to
// recognise the session by, never something to authorize with. No IP on purpose.
type DeviceInfo struct {
	Kind    string `json:"kind,omitempty"`
	Name    string `json:"name,omitempty"`
	OS      string `json:"os,omitempty"`
	Version string `json:"version,omitempty"`
}

// SessionFamily is one signed-in device: every refresh token of a session
// shares its family. RevokedAt here is the authority on "this session is
// closed", for refresh and access tokens alike.
type SessionFamily struct {
	FamilyID   string    `gorm:"type:varchar(36);primaryKey"`
	UserID     string    `gorm:"type:varchar(36);index;not null"`
	Kind       string    `gorm:"type:varchar(16);not null;default:''"`
	DeviceName string    `gorm:"type:varchar(64);not null;default:''"`
	DeviceOS   string    `gorm:"column:device_os;type:varchar(16);not null;default:''"`
	AppVersion string    `gorm:"type:varchar(32);not null;default:''"`
	SignedInAt time.Time `gorm:"not null"`
	LastUsedAt time.Time `gorm:"not null"`
	RevokedAt  *time.Time
}

// DeviceSession is one row of «Devices».
type DeviceSession struct {
	ID         string    `json:"id"`
	Kind       string    `json:"kind"`
	DeviceName string    `json:"deviceName"`
	DeviceOS   string    `json:"deviceOs"`
	Version    string    `json:"version"`
	SignedInAt time.Time `json:"signedInAt"`
	LastUsedAt time.Time `json:"lastUsedAt"`
	Current    bool      `json:"current"`
}

// DescribeDevice puts together what a request says about its device: what the
// client declares, completed from the User-Agent. `web` comes from the signed
// session, so a web session is web whatever it declares.
func DescribeDevice(declared *DeviceInfo, userAgent string, web bool) DeviceInfo {
	var out DeviceInfo
	if declared != nil {
		out = DeviceInfo{
			Kind:    declared.Kind,
			Name:    CleanDeviceText(declared.Name, 64),
			OS:      CleanDeviceText(declared.OS, 16),
			Version: CleanDeviceText(declared.Version, 32),
		}
	}
	switch out.Kind {
	case SessionKindDesktop, SessionKindAndroid, SessionKindIOS:
	default:
		out.Kind = ""
	}
	os := userAgentOS(userAgent)
	if out.OS == "" {
		out.OS = os
	}
	switch {
	case web:
		out.Kind = SessionKindWeb
		name, version := userAgentBrowser(userAgent)
		if out.Name == "" {
			out.Name = name
		}
		if out.Version == "" {
			out.Version = version
		}
	case out.Kind != "":
	case os == SessionKindAndroid || os == SessionKindIOS:
		out.Kind = os
	case strings.HasPrefix(userAgent, "Mozilla/"):
		// A webview that is not a web session is the desktop app.
		out.Kind = SessionKindDesktop
	}
	return out
}

func userAgentOS(ua string) string {
	for _, m := range []struct{ mark, os string }{
		// Order matters: Android also says Linux, and iOS says «like Mac OS X».
		{"Android", "android"}, {"iPhone", "ios"}, {"iPad", "ios"},
		{"Windows", "windows"}, {"Mac OS X", "macos"}, {"Linux", "linux"},
	} {
		if strings.Contains(ua, m.mark) {
			return m.os
		}
	}
	return ""
}

func userAgentBrowser(ua string) (name, version string) {
	for _, m := range []struct{ mark, name string }{
		// Order matters: Edge and Opera also say Chrome, and Chrome says Safari.
		{"Edg/", "Edge"}, {"OPR/", "Opera"}, {"Firefox/", "Firefox"}, {"FxiOS/", "Firefox"},
		{"CriOS/", "Chrome"}, {"Chrome/", "Chrome"}, {"Version/", "Safari"},
	} {
		if _, rest, found := strings.Cut(ua, m.mark); found {
			major, _, _ := strings.Cut(rest, ".")
			major, _, _ = strings.Cut(major, " ")
			return m.name, CleanDeviceText(major, 8)
		}
	}
	return "", ""
}
