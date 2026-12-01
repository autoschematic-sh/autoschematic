package main

import (
	"context"
	"encoding/json"
	"fmt"

	autoschematic "github.com/autoschematic-sh/autoschematic/autoschematic-sdk-go"
)

var widgetAddr = autoschematic.MustMatchAddr("widgets/[name].ron")

type dummyConnector struct {
	autoschematic.BaseConnector
	name    string
	prefix  string
	widgets map[string][]byte
}

type widgetOp struct {
	Action string `json:"action"`
}

func newDummyConnector(name string, prefix string) (autoschematic.Connector, error) {
	return &dummyConnector{
		name:   name,
		prefix: prefix,
		widgets: map[string][]byte{
			"widgets/foo.ron": []byte(`Widget(color: "red", weight: 10)`),
			"widgets/bar.ron": []byte(`Widget(color: "blue", weight: 25)`),
		},
	}, nil
}

func (c *dummyConnector) Init(context.Context) error {
	fmt.Printf("DummyConnector %q initialized for prefix %q\n", c.name, c.prefix)
	return nil
}

func (c *dummyConnector) Filter(_ context.Context, addr string) (autoschematic.FilterResponse, error) {
	if widgetAddr.MatchString(addr) {
		return autoschematic.FilterResource, nil
	}

	return autoschematic.FilterNone, nil
}

func (c *dummyConnector) List(context.Context, string) ([]string, error) {
	addrs := make([]string, 0, len(c.widgets))
	for addr := range c.widgets {
		addrs = append(addrs, addr)
	}

	return addrs, nil
}

func (c *dummyConnector) Get(_ context.Context, addr string) (autoschematic.GetResponse, error) {
	body, ok := c.widgets[addr]
	if !ok {
		return autoschematic.GetResponse{Exists: false}, nil
	}

	addrObject, err := autoschematic.FormAddrObject(widgetAddr, addr, nil)
	if err != nil {
		return autoschematic.GetResponse{}, err
	}

	return autoschematic.GetResponse{
		Exists:             true,
		ResourceDefinition: body,
		Outputs: map[string]string{
			"widget_id": "wid-" + addrObject["name"],
		},
	}, nil
}

func (c *dummyConnector) Plan(_ context.Context, addr string, current []byte, desired []byte) ([]autoschematic.PlanResponseElement, error) {
	if !widgetAddr.MatchString(addr) {
		return nil, autoschematic.InvalidAddr{Addr: addr}
	}

	switch {
	case current == nil && desired == nil:
		return nil, nil
	case desired == nil:
		return []autoschematic.PlanResponseElement{
			{
				OpDefinition:    `{"action":"delete"}`,
				FriendlyMessage: "Delete widget",
			},
		}, nil
	case current == nil:
		return []autoschematic.PlanResponseElement{
			{
				OpDefinition:    `{"action":"create"}`,
				WritesOutputs:   []string{"widget_id"},
				FriendlyMessage: "Create widget",
			},
		}, nil
	case string(current) != string(desired):
		return []autoschematic.PlanResponseElement{
			{
				OpDefinition:    `{"action":"update"}`,
				WritesOutputs:   []string{"widget_id"},
				FriendlyMessage: "Update widget",
			},
		}, nil
	default:
		return nil, nil
	}
}

func (c *dummyConnector) OpExec(_ context.Context, addr string, op string) (autoschematic.OpExecResponse, error) {
	addrObject, err := autoschematic.FormAddrObject(widgetAddr, addr, nil)
	if err != nil {
		return autoschematic.OpExecResponse{}, err
	}

	var decoded widgetOp
	if err := json.Unmarshal([]byte(op), &decoded); err != nil {
		return autoschematic.OpExecResponse{}, err
	}

	return autoschematic.OpExecResponse{
		Outputs: map[string]string{
			"widget_id": "wid-" + addrObject["name"],
		},
		FriendlyMessage: fmt.Sprintf("Executed %s on %s", decoded.Action, addr),
	}, nil
}

func main() {
	autoschematic.ConnectorMain(newDummyConnector)
}
