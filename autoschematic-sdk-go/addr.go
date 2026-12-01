package autoschematic

import (
	"fmt"
	"regexp"
	"strings"
)

// MatchAddr compiles a template containing [groupName] placeholders into a
// regular expression with named capture groups.
func MatchAddr(template string) (*regexp.Regexp, error) {
	var pattern strings.Builder
	pattern.WriteString("^")

	for i := 0; i < len(template); i++ {
		if template[i] != '[' {
			pattern.WriteString(regexp.QuoteMeta(template[i : i+1]))
			continue
		}

		i++
		start := i
		for i < len(template) && template[i] != ']' {
			i++
		}

		if i == len(template) {
			return nil, fmt.Errorf("matchAddr: unclosed [...] in pattern")
		}

		groupName := template[start:i]
		pattern.WriteString("(?P<")
		pattern.WriteString(groupName)
		pattern.WriteString(">[^/]+)")
	}

	pattern.WriteString("$")
	return regexp.Compile(pattern.String())
}

// MustMatchAddr is like MatchAddr but panics on an invalid template.
func MustMatchAddr(template string) *regexp.Regexp {
	rx, err := MatchAddr(template)
	if err != nil {
		panic(err)
	}

	return rx
}

// FormAddrObject merges named capture groups from a matched path into input.
func FormAddrObject(expr *regexp.Regexp, path string, input map[string]string) (map[string]string, error) {
	matches := expr.FindStringSubmatch(path)
	if matches == nil {
		return nil, InvalidAddr{Addr: path}
	}

	output := make(map[string]string, len(input))
	for key, value := range input {
		output[key] = value
	}

	for index, name := range expr.SubexpNames() {
		if index == 0 || name == "" {
			continue
		}

		output[name] = matches[index]
	}

	return output, nil
}

// FormPath replaces every [key] token in template with the value from addr.
func FormPath(template string, addr map[string]string) (string, error) {
	var output strings.Builder

	for i := 0; i < len(template); i++ {
		if template[i] != '[' {
			output.WriteByte(template[i])
			continue
		}

		i++
		start := i
		for i < len(template) && template[i] != ']' {
			i++
		}

		if i == len(template) {
			return "", fmt.Errorf("formPath: unclosed [...] in pattern")
		}

		key := template[start:i]
		value, ok := addr[key]
		if !ok {
			return "", fmt.Errorf("missing value for placeholder [%s]", key)
		}

		output.WriteString(value)
	}

	return output.String(), nil
}
