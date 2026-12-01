package autoschematic

import (
	"reflect"
	"testing"
)

func TestMatchAddrAndFormAddrObject(t *testing.T) {
	rx, err := MatchAddr("widgets/[name].ron")
	if err != nil {
		t.Fatalf("MatchAddr() error = %v", err)
	}

	addrObject, err := FormAddrObject(rx, "widgets/foo.ron", map[string]string{"kind": "widget"})
	if err != nil {
		t.Fatalf("FormAddrObject() error = %v", err)
	}

	want := map[string]string{
		"kind": "widget",
		"name": "foo",
	}
	if !reflect.DeepEqual(addrObject, want) {
		t.Fatalf("FormAddrObject() = %#v, want %#v", addrObject, want)
	}
}

func TestMatchAddrRejectsUnclosedPlaceholder(t *testing.T) {
	if _, err := MatchAddr("widgets/[name.ron"); err == nil {
		t.Fatal("MatchAddr() expected an error for an unclosed placeholder")
	}
}

func TestFormPath(t *testing.T) {
	path, err := FormPath("widgets/[name].ron", map[string]string{"name": "foo"})
	if err != nil {
		t.Fatalf("FormPath() error = %v", err)
	}

	if path != "widgets/foo.ron" {
		t.Fatalf("FormPath() = %q, want %q", path, "widgets/foo.ron")
	}
}

func TestFormPathMissingValue(t *testing.T) {
	if _, err := FormPath("widgets/[name].ron", map[string]string{}); err == nil {
		t.Fatal("FormPath() expected an error for a missing placeholder value")
	}
}
