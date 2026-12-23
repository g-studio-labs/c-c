package domain

import "testing"

func TestADeviceIsDescribedByWhatItDeclaresAndItsUserAgent(t *testing.T) {
	const (
		safariPhone = "Mozilla/5.0 (iPhone; CPU iPhone OS 26_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1"
		edge        = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.0.0 Safari/537.36 Edg/150.0.0.0"
		chromePhone = "Mozilla/5.0 (Linux; Android 16; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.0.0 Mobile Safari/537.36"
		webview     = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko)"
	)
	for name, c := range map[string]struct {
		declared *DeviceInfo
		agent    string
		web      bool
		want     DeviceInfo
	}{
		"web on a phone":            {nil, safariPhone, true, DeviceInfo{Kind: "web", Name: "Safari", OS: "ios", Version: "26"}},
		"edge is not chrome":        {nil, edge, true, DeviceInfo{Kind: "web", Name: "Edge", OS: "windows", Version: "150"}},
		"web on android is web":     {nil, chromePhone, true, DeviceInfo{Kind: "web", Name: "Chrome", OS: "android", Version: "150"}},
		"a web session stays web":   {&DeviceInfo{Kind: "desktop"}, edge, true, DeviceInfo{Kind: "web", Name: "Edge", OS: "windows", Version: "150"}},
		"the desktop webview":       {nil, webview, false, DeviceInfo{Kind: "desktop", OS: "linux"}},
		"says nothing":              {nil, "", false, DeviceInfo{}},
		"an unknown kind is unsaid": {&DeviceInfo{Kind: "fridge", Name: "x\x07y"}, "", false, DeviceInfo{Name: "xy"}},
	} {
		if got := DescribeDevice(c.declared, c.agent, c.web); got != c.want {
			t.Errorf("%s: got %+v, want %+v", name, got, c.want)
		}
	}
}
