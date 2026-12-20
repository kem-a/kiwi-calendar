<?xml version="1.0"?>
<!-- Flattens a GIR file into tab-separated records for gen.sh, in document order:
     N ns | T kind name ctype get-type parent disguised opaque throws | A alias-ctype
     F/G kind cid name throws (F: child of the last T, G: namespace level)
     P/R/D tag name direction nullable allow-none transfer varargs has-type type-name type-ctype
           inner-type-name array-ctype (P param, R return value, D field)
     M cid value | K ctype value type-name -->
<xsl:stylesheet version="1.0"
    xmlns:xsl="http://www.w3.org/1999/XSL/Transform"
    xmlns:g="http://www.gtk.org/introspection/core/1.0"
    xmlns:c="http://www.gtk.org/introspection/c/1.0"
    xmlns:glib="http://www.gtk.org/introspection/glib/1.0">
<xsl:output method="text" encoding="UTF-8"/>
<xsl:variable name="t" select="'&#9;'"/>
<xsl:variable name="nl" select="'&#10;'"/>

<xsl:template match="/">
  <xsl:for-each select="g:repository/g:namespace[1]">
    <xsl:value-of select="concat('N', $t, @name, $nl)"/>
    <xsl:apply-templates select="*" mode="top"/>
  </xsl:for-each>
</xsl:template>

<xsl:template mode="top" match="g:class|g:interface|g:record|g:enumeration|g:bitfield|g:callback|g:alias|g:union">
  <xsl:variable name="ct">
    <xsl:choose>
      <xsl:when test="string(@c:type) != ''"><xsl:value-of select="@c:type"/></xsl:when>
      <xsl:otherwise><xsl:value-of select="@glib:type-name"/></xsl:otherwise>
    </xsl:choose>
  </xsl:variable>
  <xsl:value-of select="concat('T', $t, local-name(), $t, @name, $t, $ct, $t, @glib:get-type, $t,
                        @parent, $t, @disguised, $t, @opaque, $t, @throws, $nl)"/>
  <xsl:if test="self::g:callback"><xsl:call-template name="callable"/></xsl:if>
  <xsl:if test="self::g:alias"><xsl:value-of select="concat('A', $t, g:type[1]/@c:type, $nl)"/></xsl:if>
  <xsl:for-each select="g:method|g:constructor|g:function">
    <xsl:value-of select="concat('F', $t, local-name(), $t, @c:identifier, $t, @name, $t, @throws, $nl)"/>
    <xsl:call-template name="callable"/>
  </xsl:for-each>
  <xsl:for-each select="g:member">
    <xsl:value-of select="concat('M', $t, @c:identifier, $t, @value, $nl)"/>
  </xsl:for-each>
  <xsl:for-each select="g:field">
    <xsl:call-template name="node"><xsl:with-param name="r" select="'D'"/></xsl:call-template>
  </xsl:for-each>
</xsl:template>

<xsl:template mode="top" match="g:function">
  <xsl:value-of select="concat('G', $t, 'function', $t, @c:identifier, $t, @name, $t, @throws, $nl)"/>
  <xsl:call-template name="callable"/>
</xsl:template>

<xsl:template mode="top" match="g:constant">
  <xsl:value-of select="concat('K', $t, @c:type, $t, @value, $t, g:type[1]/@name, $nl)"/>
</xsl:template>

<xsl:template mode="top" match="*"/>

<xsl:template name="callable">
  <xsl:for-each select="g:parameters[1]/*">
    <xsl:call-template name="node"><xsl:with-param name="r" select="'P'"/></xsl:call-template>
  </xsl:for-each>
  <xsl:for-each select="g:return-value[1]">
    <xsl:call-template name="node"><xsl:with-param name="r" select="'R'"/></xsl:call-template>
  </xsl:for-each>
</xsl:template>

<xsl:template name="node">
  <xsl:param name="r"/>
  <xsl:value-of select="concat($r, $t, local-name(), $t, @name, $t, @direction, $t, @nullable, $t,
                        @allow-none, $t, @transfer-ownership, $t, count(g:varargs[1]), $t,
                        count(g:type[1]), $t, g:type[1]/@name, $t, g:type[1]/@c:type, $t,
                        g:type[1]/g:type[1]/@name, $t, g:array[1]/@c:type, $nl)"/>
</xsl:template>
</xsl:stylesheet>
